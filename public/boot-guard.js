// Runs before the module bundle so a failed script load or a boot-time
// exception shows readable text instead of a silent white screen.
//
// This lives in `public/` rather than inline in `index.html` because the app
// ships a strict Content-Security-Policy without `'unsafe-inline'` scripts.
(function () {
  function report(message) {
    var root = document.getElementById("root");
    if (!root) return;
    var banner = document.getElementById("boot-error");
    if (!banner) {
      banner = document.createElement("pre");
      banner.id = "boot-error";
      root.appendChild(banner);
    }
    banner.textContent = "OpenDrop failed to start\n\n" + message;
  }

  window.addEventListener(
    "error",
    function (event) {
      var target = event.target;
      if (target && target !== window && target.tagName) {
        report(
          "Could not load " +
            (target.src || target.href || target.tagName.toLowerCase()),
        );
        return;
      }
      report(
        (event.message || "Unknown error") +
          (event.filename ? "\n" + event.filename + ":" + event.lineno : ""),
      );
    },
    true,
  );

  window.addEventListener("unhandledrejection", function (event) {
    var reason = event.reason;
    report((reason && (reason.stack || reason.message)) || String(reason));
  });
})();
