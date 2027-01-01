  (function initStatsTooltips() {
    var targets = document.querySelectorAll("[data-chart-tooltip]");
    if (!targets.length || !document.body) {
      return;
    }
    var tip = document.createElement("div");
    tip.className = "chart-tooltip-popover";
    tip.setAttribute("role", "tooltip");
    tip.hidden = true;
    document.body.appendChild(tip);
    var active = null;

    function positionAt(x, y) {
      var rect = tip.getBoundingClientRect();
      var left = x - rect.width / 2;
      left = Math.max(8, Math.min(left, window.innerWidth - rect.width - 8));
      var top = y - rect.height - 12;
      if (top < 8) {
        top = y + 16;
      }
      tip.style.left = left + "px";
      tip.style.top = top + "px";
    }

    function positionForElement(element) {
      var rect = element.getBoundingClientRect();
      positionAt(rect.left + rect.width / 2, rect.top + Math.min(rect.height / 2, 18));
    }

    function show(element, event) {
      active = element;
      tip.textContent = element.getAttribute("data-chart-tooltip") || "";
      tip.hidden = false;
      if (event && typeof event.clientX === "number") {
        positionAt(event.clientX, event.clientY);
      } else {
        positionForElement(element);
      }
    }

    function hide(element) {
      if (element && active !== element) {
        return;
      }
      active = null;
      tip.hidden = true;
    }

    Array.prototype.forEach.call(targets, function (element) {
      element.addEventListener("pointerenter", function (event) {
        show(element, event);
      });
      element.addEventListener("pointermove", function (event) {
        if (active === element) {
          positionAt(event.clientX, event.clientY);
        }
      });
      element.addEventListener("pointerleave", function () {
        hide(element);
      });
      element.addEventListener("focus", function () {
        show(element, null);
      });
      element.addEventListener("blur", function () {
        hide(element);
      });
    });
    document.addEventListener(
      "scroll",
      function () {
        hide(null);
      },
      true
    );
  })();

  if (window.matchMedia) {
    var themeQuery = window.matchMedia("(prefers-color-scheme: dark)");
    var onSystemThemeChange = function () {
      if (readThemePreference() === "system") {
        applyTheme("system");
      }
    };
    if (themeQuery.addEventListener) {
      themeQuery.addEventListener("change", onSystemThemeChange);
    } else if (themeQuery.addListener) {
      themeQuery.addListener(onSystemThemeChange);
    }
  }
})();
