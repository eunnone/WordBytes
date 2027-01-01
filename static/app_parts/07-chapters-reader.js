  (function initChapterSidebar() {
    var toggle = document.querySelector("[data-chapters-toggle]");
    var sidebar = document.querySelector("[data-chapter-sidebar]");
    if (!toggle || !sidebar) {
      return;
    }
    function isOpen() {
      return document.documentElement.getAttribute("data-chapters-sidebar") === "on";
    }
    function setOpen(open, persist) {
      document.documentElement.setAttribute(
        "data-chapters-sidebar",
        open ? "on" : "off"
      );
      toggle.setAttribute("aria-expanded", open ? "true" : "false");
      if (persist) {
        try {
          localStorage.setItem("wordbytes.reader.chaptersSidebar", open ? "on" : "off");
        } catch (error) {}
      }
      if (open) {
        var current = sidebar.querySelector(".chapter-menu-link.is-current");
        if (current) {
          var sidebarRect = sidebar.getBoundingClientRect();
          var currentRect = current.getBoundingClientRect();
          sidebar.scrollTop = Math.max(
            0,
            sidebar.scrollTop + (currentRect.top - sidebarRect.top) - 48
          );
        }
      }
    }
    toggle.addEventListener("click", function () {
      setOpen(!isOpen(), true);
    });
    var close = sidebar.querySelector("[data-chapters-close]");
    if (close) {
      close.addEventListener("click", function () {
        setOpen(false, true);
        toggle.focus();
      });
    }
    registerEscapeLayer(40, function () {
      if (isOpen() && window.matchMedia("(max-width: 900px)").matches) {
        setOpen(false, true);
        toggle.focus();
        return true;
      }
      return false;
    });
    setOpen(isOpen(), false);
  })();

  // Reading view: font size, line spacing, column width, and dark mode
  // are stored only in the browser. The <head> script applies them already
  // before the first paint; only the controls are added here.
  (function initReaderControls() {
    var root = document.documentElement;
    var FONT_MIN = 70;
    var FONT_MAX = 250;
    var FONT_DEFAULT = 100;
    var LEADING_VALUES = ["compact", "normal", "relaxed"];
    var WIDTH_VALUES = ["narrow", "normal", "wide", "xwide"];
    var FONT_FAMILY_VALUES = [
      "system",
      "literata",
      "lora",
      "merriweather",
      "atkinson",
    ];

    function write(key, value) {
      try {
        localStorage.setItem(key, value);
      } catch (error) {}
    }

    var toolbar = document.querySelector(".reader-toolbar");
    var fontInput = toolbar
      ? toolbar.querySelector("[data-reader-font-input]")
      : null;
    var fontSteps = toolbar
      ? toolbar.querySelectorAll("[data-reader-font-step]")
      : [];
    var fontPercent = parseInt(
      root.getAttribute("data-reader-font-percent") || "",
      10
    );
    if (!isFinite(fontPercent)) {
      fontPercent = FONT_DEFAULT;
    }

    function clampFont(value) {
      var number = Math.round(Number(value));
      if (!isFinite(number)) {
        return FONT_DEFAULT;
      }
      return Math.min(FONT_MAX, Math.max(FONT_MIN, number));
    }

    function applyFontPercent(value) {
      var percent = clampFont(value);
      root.style.setProperty("--reader-font-scale", String(percent / 100));
      root.setAttribute("data-reader-font-percent", String(percent));
      if (fontInput) {
        fontInput.value = String(percent);
      }
      write("wordbytes.reader.fontPercent", String(percent));
      try {
        localStorage.removeItem("wordbytes.reader.font");
      } catch (error) {}
    }

    if (fontInput) {
      applyFontPercent(fontPercent);
      fontInput.addEventListener("change", function () {
        applyFontPercent(fontInput.value);
      });
    }
    fontSteps.forEach(function (button) {
      button.addEventListener("click", function () {
        var delta = parseInt(
          button.getAttribute("data-reader-font-step") || "0",
          10
        );
        var current = fontInput
          ? fontInput.value
          : root.getAttribute("data-reader-font-percent");
        applyFontPercent(clampFont(current) + delta);
      });
    });

    var fontFamilySelect = toolbar
      ? toolbar.querySelector("[data-reader-font-family]")
      : null;
    if (fontFamilySelect) {
      var fontFamily = root.getAttribute("data-reader-font") || "system";
      if (FONT_FAMILY_VALUES.indexOf(fontFamily) < 0) {
        fontFamily = "system";
      }
      fontFamilySelect.value = fontFamily;
      fontFamilySelect.addEventListener("change", function () {
        var value = fontFamilySelect.value;
        if (FONT_FAMILY_VALUES.indexOf(value) < 0) {
          return;
        }
        if (value === "system") {
          root.removeAttribute("data-reader-font");
        } else {
          root.setAttribute("data-reader-font", value);
        }
        write("wordbytes.reader.fontFamily", value);
      });
    }

    var leadingSelect = toolbar
      ? toolbar.querySelector("[data-reader-leading]")
      : null;
    if (leadingSelect) {
      var leading = root.getAttribute("data-reader-leading") || "normal";
      if (LEADING_VALUES.indexOf(leading) < 0) {
        leading = "normal";
      }
      leadingSelect.value = leading;
      leadingSelect.addEventListener("change", function () {
        var value = leadingSelect.value;
        if (LEADING_VALUES.indexOf(value) < 0) {
          return;
        }
        root.setAttribute("data-reader-leading", value);
        write("wordbytes.reader.leading", value);
      });
    }

    var widthSelect = toolbar
      ? toolbar.querySelector("[data-reader-width]")
      : null;
    if (widthSelect) {
      var width = root.getAttribute("data-reader-width") || "normal";
      if (WIDTH_VALUES.indexOf(width) < 0) {
        width = "normal";
      }
      widthSelect.value = width;
      widthSelect.addEventListener("change", function () {
        var value = widthSelect.value;
        if (WIDTH_VALUES.indexOf(value) < 0) {
          return;
        }
        root.setAttribute("data-reader-width", value);
        write("wordbytes.reader.width", value);
      });
    }

    var modeSelect = toolbar
      ? toolbar.querySelector("[data-reader-mode-select]")
      : null;
    if (modeSelect) {
      var initialMode =
        root.getAttribute("data-reader-mode") === "scroll" ? "scroll" : "pages";
      modeSelect.value = initialMode;
      modeSelect.addEventListener("change", function () {
        var mode = modeSelect.value === "scroll" ? "scroll" : "pages";
        if (mode === initialMode) {
          return;
        }
        initialMode = mode;
        write("wordbytes.reader.mode", mode);
        if (mode === "scroll") {
          root.setAttribute("data-reader-mode", "scroll");
        } else {
          root.removeAttribute("data-reader-mode");
        }
        var jump = document.querySelector("[data-page-jump]");
        var page = jump ? jump.getAttribute("data-page-number") : "";
        var textId = jump ? jump.getAttribute("data-text-id") : "";
        var isPeek = jump ? jump.getAttribute("data-peek") === "true" : false;
        if (page && textId && !isPeek) {
          window.location.assign(
            "/texts/" +
              encodeURIComponent(textId) +
              "/pages/" +
              encodeURIComponent(page)
          );
        } else {
          window.location.reload();
        }
      });
    }

    var darkToggle = toolbar
      ? toolbar.querySelector("[data-reader-dark]")
      : null;
    if (darkToggle) {
      darkToggle.checked = resolveTheme(readThemePreference()) === "dark";
      darkToggle.addEventListener("change", function () {
        setThemePreference(darkToggle.checked ? "dark" : "light");
      });
    }

    var focusToggle = toolbar
      ? toolbar.querySelector("[data-reader-focus-toggle]")
      : null;
    if (focusToggle) {
      focusToggle.checked = root.getAttribute("data-reader-focus") === "on";
      focusToggle.addEventListener("change", function () {
        if (focusToggle.checked) {
          root.setAttribute("data-reader-focus", "on");
          write("wordbytes.reader.focus", "on");
        } else {
          root.removeAttribute("data-reader-focus");
          write("wordbytes.reader.focus", "off");
        }
      });
    }

    var formatToggle = toolbar
      ? toolbar.querySelector("[data-reader-format-toggle]")
      : null;
    if (formatToggle) {
      formatToggle.checked = root.getAttribute("data-reader-formats") !== "off";
      formatToggle.addEventListener("change", function () {
        if (formatToggle.checked) {
          root.removeAttribute("data-reader-formats");
          write("wordbytes.reader.formats", "on");
        } else {
          root.setAttribute("data-reader-formats", "off");
          write("wordbytes.reader.formats", "off");
        }
      });
    }
  })();

  // Vocabulary search runs after a short pause when at least two characters
  // are present. The filter form itself is not swapped, so focus and caret stay.
