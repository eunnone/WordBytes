  (function initHelpPanel() {
    var toggle = document.querySelector("[data-help-toggle]");
    var panel = document.getElementById("help-panel");
    if (!toggle || !panel) {
      return;
    }
    var loaded = false;
    function setOpen(open) {
      panel.hidden = !open;
      toggle.setAttribute("aria-expanded", open ? "true" : "false");
      if (open && !loaded) {
        loaded = true;
        fetch("/help", { headers: { "HX-Request": "true" } })
          .then(function (response) {
            return response.ok ? response.text() : null;
          })
          .then(function (html) {
            if (!html) {
              loaded = false;
              return;
            }
            panel.innerHTML = html;
            if (window.htmx) {
              window.htmx.process(panel);
            }
          })
          .catch(function () {
            loaded = false;
          });
      }
    }
    toggle.addEventListener("click", function (event) {
      event.stopPropagation();
      setOpen(panel.hidden);
    });
    panel.addEventListener("click", function (event) {
      var target = event.target;
      if (target && target.closest && target.closest("[data-help-close]")) {
        setOpen(false);
      }
    });
    document.addEventListener("click", function (event) {
      if (
        !panel.hidden &&
        !panel.contains(event.target) &&
        !toggle.contains(event.target)
      ) {
        setOpen(false);
      }
    });
    registerEscapeLayer(20, function () {
      if (!panel.hidden) {
        setOpen(false);
        return true;
      }
      return false;
    });
  })();

  // After saving in the panel, HTMX updates all spans of the same word.
