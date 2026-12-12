//! Best-effort BLE wake-up advertisement for Quick Share.
//!
//! Android's sender only rescans for the mDNS/TCP transport after it has seen a
//! Nearby Share BLE beacon, so a Mac that speaks nothing but mDNS can stay
//! invisible on phones whose Wi-Fi scan is throttled. The beacon is a BLE
//! advertisement for service `0xFE2C` whose service data starts with a fixed
//! trigger prefix.
//!
//! CoreBluetooth refuses `CBAdvertisementDataServiceDataKey` outright on macOS
//! (see grishka/NearDrop#91), so the payload cannot travel where Android
//! expects it. This mirrors what Google's own `google/nearby` Apple backend
//! does: advertise the service through `CBAdvertisementDataServiceUUIDsKey` and
//! smuggle a base64 slice of the service data through
//! `CBAdvertisementDataLocalNameKey`, truncated to the 22 bytes that key
//! allows. That fallback only works if Play Services has the matching server
//! flag enabled, which is why the mDNS record stays authoritative and every
//! failure here is logged rather than propagated.

use std::sync::mpsc::{Receiver, Sender};

use anyhow::{Result, anyhow};
// Only the macOS advertiser and the tests below read these, so they are gated
// to keep a non-Apple build free of unused-import errors under `-D warnings`.
#[cfg(any(target_os = "macos", test))]
use base64::{Engine as _, engine::general_purpose::STANDARD};
#[cfg(any(target_os = "macos", test))]
use rand::Rng;

/// The Nearby Share BLE service Android scans for.
#[cfg(target_os = "macos")]
const SERVICE_UUID: &str = "0000FE2C-0000-1000-8000-00805F9B34FB";

/// `CBAdvertisementDataLocalNameKey` is capped at 22 base64 characters by the
/// CoreBluetooth fallback, which is also the slice Google's implementation uses.
#[cfg(any(target_os = "macos", test))]
const MAX_ENCODED_SERVICE_DATA: usize = 22;

/// Nearby Share's fixed trigger prefix. The ten trailing bytes are random so
/// two Macs advertising at once do not look like the same endpoint.
#[cfg(any(target_os = "macos", test))]
const TRIGGER_PREFIX: [u8; 14] = [
    0xFC, 0x12, 0x8E, 0x01, 0x42, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

type Ready = tokio::sync::oneshot::Sender<Result<()>>;

/// A running BLE advertisement. Dropping it withdraws the advertisement.
pub struct BleAdvertiser {
    stop: Sender<()>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl BleAdvertiser {
    /// Start advertising the Quick Share beacon.
    ///
    /// The advertisement lives on its own thread because CoreBluetooth's
    /// manager and delegate are neither `Send` nor `Sync`, while the receiver
    /// state they belong to has to be.
    pub async fn start() -> Result<Self> {
        let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
        let (stop_tx, stop_rx) = std::sync::mpsc::channel();

        let worker = std::thread::Builder::new()
            .name("opendrop-quickshare-ble".to_string())
            .spawn(move || run(ready_tx, stop_rx))
            .map_err(|err| anyhow!("spawning the Quick Share BLE thread: {err}"))?;

        match ready_rx.await {
            Ok(Ok(())) => Ok(Self {
                stop: stop_tx,
                worker: Some(worker),
            }),
            Ok(Err(err)) => {
                let _ = worker.join();
                Err(err)
            }
            Err(_) => {
                let _ = worker.join();
                Err(anyhow!(
                    "the Quick Share BLE thread exited before it could advertise"
                ))
            }
        }
    }
}

impl Drop for BleAdvertiser {
    fn drop(&mut self) {
        // The worker parks on this channel, so the join returns as soon as it
        // is told to stop.
        let _ = self.stop.send(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// Build the 24-byte service data Android watches for.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn trigger_data() -> [u8; 24] {
    let mut data = [0u8; 24];
    data[..TRIGGER_PREFIX.len()].copy_from_slice(&TRIGGER_PREFIX);
    rand::rng().fill_bytes(&mut data[TRIGGER_PREFIX.len()..]);
    data
}

/// Base64-encode the service data into the local-name slot CoreBluetooth
/// leaves open for it, truncated to the length that slot supports.
///
/// This is standard base64 rather than the URL-safe alphabet the mDNS record
/// uses, because it is the encoding Play Services decodes on the other end.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn service_data_name(data: &[u8]) -> String {
    let encoded = STANDARD.encode(data);
    encoded[..encoded.len().min(MAX_ENCODED_SERVICE_DATA)].to_string()
}

fn run(ready: Ready, stop: Receiver<()>) {
    platform::run(ready, stop);
}

#[cfg(target_os = "macos")]
mod platform {
    use std::time::{Duration, Instant};

    use anyhow::{Result, anyhow};
    use dispatch2::DispatchQueue;
    use objc2::{
        AllocAnyThread, define_class, msg_send,
        rc::Retained,
        runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject},
    };
    use objc2_core_bluetooth::{
        CBAdvertisementDataLocalNameKey, CBAdvertisementDataServiceUUIDsKey, CBManager,
        CBManagerAuthorization, CBManagerState, CBPeripheralManager, CBPeripheralManagerDelegate,
        CBUUID,
    };
    use objc2_foundation::{NSArray, NSDictionary, NSString};

    use super::{Ready, SERVICE_UUID, service_data_name, trigger_data};

    /// How long Bluetooth gets to report `PoweredOn` before the beacon is
    /// skipped. macOS powers the controller up lazily, so an immediate check
    /// almost always sees `Unknown`.
    const POWER_ON_TIMEOUT: Duration = Duration::from_secs(3);

    /// How long the controller gets to confirm the advertisement registered.
    const ADVERTISE_TIMEOUT: Duration = Duration::from_secs(1);

    struct DelegateIvars;

    define_class!(
        // SAFETY: NSObject has no subclassing requirements and this class has
        // no ivars worth dropping and no `Drop` implementation.
        #[unsafe(super(NSObject))]
        #[name = "OpenDropQuickShareBle"]
        #[ivars = DelegateIvars]
        struct Delegate;

        // SAFETY: `NSObjectProtocol` has no safety requirements.
        unsafe impl NSObjectProtocol for Delegate {}

        // SAFETY: `CBPeripheralManagerDelegate` has no safety requirements and
        // the one required method has the expected signature.
        unsafe impl CBPeripheralManagerDelegate for Delegate {
            #[unsafe(method(peripheralManagerDidUpdateState:))]
            fn did_update_state(&self, peripheral: &CBPeripheralManager) {
                // Advertising failures surface through `isAdvertising` in
                // `advertise`, so this only keeps the state visible in logs.
                let state = unsafe { peripheral.state() };
                if state != CBManagerState::PoweredOn {
                    eprintln!("opendrop: Quick Share Bluetooth state is {state:?}");
                }
            }
        }
    );

    impl Delegate {
        fn new() -> Retained<Self> {
            let this = Self::alloc().set_ivars(DelegateIvars);
            unsafe { msg_send![super(this), init] }
        }
    }

    /// Everything the advertisement needs to outlive the setup call.
    struct Platform {
        manager: Retained<CBPeripheralManager>,
        // CoreBluetooth keeps a *weak* delegate, so the advertisement breaks
        // as soon as this is dropped.
        _delegate: Retained<Delegate>,
        _queue: dispatch2::DispatchRetained<DispatchQueue>,
    }

    pub(super) fn run(ready: Ready, stop: super::Receiver<()>) {
        match advertise() {
            Ok(platform) => {
                let _ = ready.send(Ok(()));
                // Park until the receiver stops, keeping the manager alive.
                let _ = stop.recv();
                unsafe { platform.manager.stopAdvertising() };
            }
            Err(err) => {
                let _ = ready.send(Err(err));
            }
        }
    }

    fn advertise() -> Result<Platform> {
        // Allocating a `CBPeripheralManager` is what raises the TCC prompt.
        // Read the standing decision first, so a user who already denied (or
        // is restricted) is never asked again on every launch — the beacon is
        // a wake-up hint, and mDNS still carries Quick Share without it.
        let authorization = unsafe { CBManager::authorization_class() };
        if authorization == CBManagerAuthorization::Denied
            || authorization == CBManagerAuthorization::Restricted
        {
            return Err(anyhow!(
                "Bluetooth access is denied for OpenDrop; leaving the BLE beacon off"
            ));
        }

        let delegate = Delegate::new();
        let queue = DispatchQueue::new("com.opendrop.quickshare.ble", None);
        let manager = unsafe {
            CBPeripheralManager::initWithDelegate_queue(
                CBPeripheralManager::alloc(),
                Some(ProtocolObject::from_ref(&*delegate)),
                Some(&queue),
            )
        };

        wait_until_powered_on(&manager)?;

        let data = trigger_data();
        let uuid = unsafe { CBUUID::UUIDWithString(&NSString::from_str(SERVICE_UUID)) };
        let uuids = NSArray::from_slice(&[&*uuid]);
        let name = NSString::from_str(&service_data_name(&data));

        let uuids: Retained<AnyObject> = unsafe { Retained::cast_unchecked(uuids) };
        let name: Retained<AnyObject> = unsafe { Retained::cast_unchecked(name) };
        let keys = unsafe {
            [
                CBAdvertisementDataServiceUUIDsKey,
                CBAdvertisementDataLocalNameKey,
            ]
        };
        let advertisement =
            NSDictionary::<NSString, AnyObject>::from_slices(&keys, &[&*uuids, &*name]);

        unsafe { manager.startAdvertising(Some(&advertisement)) };
        // `startAdvertising:` returns before the controller has registered the
        // advertisement, so poll briefly instead of trusting the first read.
        let deadline = Instant::now() + ADVERTISE_TIMEOUT;
        while !unsafe { manager.isAdvertising() } {
            if Instant::now() >= deadline {
                return Err(anyhow!(
                    "CoreBluetooth refused the Quick Share BLE advertisement"
                ));
            }
            std::thread::sleep(Duration::from_millis(50));
        }

        Ok(Platform {
            manager,
            _delegate: delegate,
            _queue: queue,
        })
    }

    fn wait_until_powered_on(manager: &CBPeripheralManager) -> Result<()> {
        let deadline = Instant::now() + POWER_ON_TIMEOUT;
        loop {
            let state = unsafe { manager.state() };
            match state {
                CBManagerState::PoweredOn => return Ok(()),
                CBManagerState::Unauthorized => {
                    return Err(anyhow!(
                        "Bluetooth access was denied; grant it in System Settings"
                    ));
                }
                CBManagerState::Unsupported => {
                    return Err(anyhow!("this Mac does not support Bluetooth LE"));
                }
                _ if Instant::now() >= deadline => {
                    return Err(anyhow!(
                        "Bluetooth did not power on within {} seconds (state {state:?})",
                        POWER_ON_TIMEOUT.as_secs()
                    ));
                }
                _ => std::thread::sleep(Duration::from_millis(100)),
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use anyhow::anyhow;

    use super::Ready;

    pub(super) fn run(ready: Ready, _stop: super::Receiver<()>) {
        let _ = ready.send(Err(anyhow!(
            "Quick Share BLE advertising is only implemented on macOS"
        )));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trigger_data_carries_the_nearby_share_prefix() {
        let data = trigger_data();
        assert_eq!(data.len(), 24);
        assert_eq!(data[..TRIGGER_PREFIX.len()], TRIGGER_PREFIX);
    }

    #[test]
    fn service_data_name_keeps_the_prefix_when_truncated() {
        let name = service_data_name(&trigger_data());
        assert!(!name.is_empty());
        assert!(name.len() <= MAX_ENCODED_SERVICE_DATA);

        // The truncation leaves trailing base64 bits dangling, so only whole
        // quartets can be decoded; that still covers the whole trigger prefix.
        let whole = name.len() - name.len() % 4;
        let decoded = STANDARD
            .decode(&name[..whole])
            .expect("whole base64 quartets decode");
        assert_eq!(decoded[..TRIGGER_PREFIX.len()], TRIGGER_PREFIX);
    }
}
