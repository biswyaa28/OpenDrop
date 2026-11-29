//! Lazy, retryable engine bootstrap.
//!
//! Binding the iroh endpoint is network I/O: on a cold, offline or captive
//! network it can take seconds, and it can fail outright. Doing that inside
//! Tauri's `setup` callback blocked the main thread and made any failure fatal
//! — a `setup` error means no window is ever shown, so the frontend's "Try
//! again" button could never run.
//!
//! Instead the engine starts on demand, from the first IPC command. A failure
//! surfaces as an ordinary command error (which the boot screen already renders
//! with a retry button), and every later command simply attempts again.

use std::sync::{Arc, Mutex};

use tauri::AppHandle;
use tokio::sync::Mutex as AsyncMutex;

use crate::p2p::{self, AppState};

pub struct Engine {
    app: AppHandle,
    /// Serialises bootstrap attempts, so the three parallel commands the
    /// frontend fires on mount cannot bind three endpoints.
    gate: AsyncMutex<()>,
    state: Mutex<Option<Arc<AppState>>>,
}

impl Engine {
    pub fn new(app: AppHandle) -> Self {
        Self {
            app,
            gate: AsyncMutex::new(()),
            state: Mutex::new(None),
        }
    }

    /// The running engine, booting it first if this is the first caller.
    pub async fn state(&self) -> Result<Arc<AppState>, String> {
        if let Some(state) = self.cached() {
            return Ok(state);
        }

        // Only one attempt runs at a time; the others wait and then observe the
        // freshly installed state instead of binding their own endpoint.
        let _guard = self.gate.lock().await;
        if let Some(state) = self.cached() {
            return Ok(state);
        }

        let state = p2p::initialize(self.app.clone())
            .await
            .map_err(|err| format!("{err:#}"))?;
        if let Ok(mut slot) = self.state.lock() {
            *slot = Some(state.clone());
        }
        Ok(state)
    }

    /// The engine if it is already running, without triggering a bootstrap.
    pub fn cached(&self) -> Option<Arc<AppState>> {
        self.state.lock().ok().and_then(|slot| slot.clone())
    }
}
