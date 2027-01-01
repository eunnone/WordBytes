(function () {
  "use strict";

  var STATUS_CLASSES = [
    "status-unknown",
    "status-learning",
    "status-known",
    "status-ignored"
  ];

  function setStatusClasses(element, status) {
    STATUS_CLASSES.forEach(function (cssClass) {
      element.classList.remove(cssClass);
    });
    element.classList.add(status);
  }

  // Server-rendered UI copy and labels (templates/partials/app_config.html).
  var appConfigEl = null;
  function appConfig(key, fallback) {
    if (!appConfigEl) {
      appConfigEl = document.getElementById("app-config");
    }
    var value = appConfigEl ? appConfigEl.getAttribute("data-" + key) : null;
    return value || fallback || "";
  }

  // Reader pages and the Player subtitle overlay share the same word-panel,
  // hover, quick-lookup and undo behavior.
  var INTERACTIVE_WORD_CONTAINER_SELECTOR = ".reader-text, .player-subtitles";
  // Active controller for the optional continuous-scroll reading mode.
  var readerScroll = null;
  function hasInteractiveWords() {
    return !!document.querySelector(INTERACTIVE_WORD_CONTAINER_SELECTOR);
  }

  // Escape handlers registered by transient layers (help, menus, sidebar).
  // The central keydown router below runs them in priority order before it
  // falls back to clearing the term panel.
  var escapeLayers = [];
  function registerEscapeLayer(priority, handler) {
    escapeLayers.push({ priority: priority, handler: handler });
  }

  function readThemePreference() {
    var value = null;
    try {
      value = localStorage.getItem("wordbytes.theme");
    } catch (error) {}
    return value === "light" || value === "dark" ? value : "system";
  }

  function resolveTheme(preference) {
    if (preference === "light" || preference === "dark") {
      return preference;
    }
    return window.matchMedia &&
      window.matchMedia("(prefers-color-scheme: dark)").matches
      ? "dark"
      : "light";
  }

  function applyTheme(preference) {
    var resolved = resolveTheme(preference);
    if (resolved === "dark") {
      document.documentElement.setAttribute("data-theme", "dark");
    } else {
      document.documentElement.removeAttribute("data-theme");
    }
    var darkToggle = document.querySelector(".reader-toolbar [data-reader-dark]");
    if (darkToggle) {
      darkToggle.checked = resolved === "dark";
    }
    var group = document.querySelector("[data-theme-choice]");
    if (group) {
      group.querySelectorAll('input[name="theme"]').forEach(function (radio) {
        radio.checked = radio.value === preference;
      });
    }
  }

  // Single entry point for theme changes from anywhere: the settings
  // radios, the reader display panel, or the system-theme listener.
  function setThemePreference(preference) {
    try {
      localStorage.setItem("wordbytes.theme", preference);
    } catch (error) {}
    applyTheme(preference);
  }

  // Highlight the main-navigation entry for the current section, like the
  // active tab in the reference screenshot. Reader/text pages belong to
  // the library section.
