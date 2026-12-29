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
  (function initNavHighlight() {
    var path = window.location.pathname || "/";
    var section = null;
    if (path === "/") {
      section = "library";
    } else if (path.indexOf("/vocabulary") === 0) {
      section = "vocabulary";
    } else if (path.indexOf("/study-list") === 0) {
      section = "study-list";
    } else if (path.indexOf("/player") === 0) {
      section = "player";
    } else if (path.indexOf("/stats") === 0) {
      section = "stats";
    } else if (path.indexOf("/lab") === 0) {
      section = "lab";
    } else if (path.indexOf("/settings") === 0) {
      section = "settings";
    } else if (path.indexOf("/texts/") === 0 || path.indexOf("/import") === 0) {
      section = "library";
    }
    if (!section) {
      return;
    }
    document.querySelectorAll(".site-nav a[data-nav]").forEach(function (link) {
      if (link.getAttribute("data-nav") === section) {
        link.classList.add("is-active");
        link.setAttribute("aria-current", "page");
      }
    });
  })();

  // Library row actions: inline rename in the title cell (pencil button or
  // the menu's Rename item) and two-step delete inside the row menu.
  (function initLibraryRowActions() {
    function activateRename(formId) {
      var form = document.getElementById(formId);
      if (!form) {
        return;
      }
      var cell = form.closest("td");
      var display = cell ? cell.querySelector("[data-title-display]") : null;
      if (display) {
        display.hidden = true;
      }
      form.hidden = false;
      var input = form.querySelector("input[name='title']");
      if (input) {
        input.focus();
        input.select();
      }
    }

    function cancelRename(form) {
      var cell = form.closest("td");
      var display = cell ? cell.querySelector("[data-title-display]") : null;
      form.hidden = true;
      if (display) {
        display.hidden = false;
        var trigger = display.querySelector("[data-rename-trigger]");
        if (trigger) {
          trigger.focus();
        }
      }
    }

    document.addEventListener("click", function (event) {
      var target = event.target;
      if (!target || !target.closest) {
        return;
      }
      var renameTrigger = target.closest("[data-rename-trigger]");
      if (renameTrigger) {
        document.querySelectorAll(".row-menu[open]").forEach(function (menu) {
          menu.removeAttribute("open");
        });
        activateRename(renameTrigger.getAttribute("data-rename-trigger"));
        return;
      }
      var renameCancel = target.closest("[data-rename-cancel]");
      if (renameCancel) {
        var cancelForm = document.getElementById(
          renameCancel.getAttribute("data-rename-cancel")
        );
        if (cancelForm) {
          cancelRename(cancelForm);
        }
        return;
      }
      var deleteStart = target.closest("[data-delete-start]");
      if (deleteStart) {
        var form = deleteStart.closest("[data-delete-form]") || deleteStart.form;
        if (form) {
          var confirmBox = form.querySelector(".delete-confirm");
          if (confirmBox) {
            deleteStart.hidden = true;
            confirmBox.hidden = false;
            var cancelBtn = confirmBox.querySelector("[data-delete-cancel]");
            if (cancelBtn) {
              cancelBtn.focus();
            }
          }
        }
        return;
      }
      var deleteCancel = target.closest("[data-delete-cancel]");
      if (deleteCancel) {
        var deleteForm =
          deleteCancel.closest("[data-delete-form]") || deleteCancel.form;
        if (deleteForm) {
          var box = deleteForm.querySelector(".delete-confirm");
          var startBtn = deleteForm.querySelector("[data-delete-start]");
          if (box) {
            box.hidden = true;
          }
          if (startBtn) {
            startBtn.hidden = false;
            startBtn.focus();
          }
        }
      }
    });

    document.addEventListener("keydown", function (event) {
      if (event.key !== "Escape") {
        return;
      }
      var target = event.target;
      if (
        target &&
        target.closest &&
        target.closest(".rename-inline") &&
        !target.closest(".rename-inline").hidden
      ) {
        cancelRename(target.closest(".rename-inline"));
      }
    });
  })();

  // Help panel: the ? button in the navigation toggles a small quick-start
  // card (fetched once from /help so it shows the configured keys). Esc, the
  // close button, or a click outside dismisses it.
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
  function applyTermUpdate(detail) {
    if (!detail.key) {
      return;
    }

    document.querySelectorAll(".word[data-key]").forEach(function (element) {
      if (element.getAttribute("data-key") !== detail.key) {
        return;
      }
      if (detail.status) {
        setStatusClasses(element, detail.status);
      }
      if (detail.id) {
        element.setAttribute("data-term-id", String(detail.id));
        element.setAttribute("hx-get", "/terms/" + detail.id + "/panel");
      }
    });
  }

  function updateSpans(event) {
    applyTermUpdate(event.detail || {});
  }

  // The vocabulary list shows the same status as the panel; after saving,
  // the badge and row action must be updated as well.
  function updateRows(event) {
    var detail = event.detail || {};
    if (!detail.id && !detail.key) {
      return;
    }

    document.querySelectorAll("tr[data-term-id]").forEach(function (row) {
      var idMatches =
        detail.id && row.getAttribute("data-term-id") === String(detail.id);
      var keyMatches = detail.key && row.getAttribute("data-key") === detail.key;
      if (!idMatches && !keyMatches) {
        return;
      }

      var badge = row.querySelector(".status-badge");
      if (badge && detail.status) {
        setStatusClasses(badge, detail.status);
        badge.setAttribute("data-status", detail.status);
        if (detail.label) {
          badge.textContent = detail.label;
        }
      }

      if (detail.id) {
        row.setAttribute("data-term-id", String(detail.id));
        var button = row.querySelector("button[hx-get]");
        if (button) {
          button.setAttribute("hx-get", "/terms/" + detail.id + "/panel");
        }
      }
      if (detail.key && idMatches) {
        row.setAttribute("data-key", detail.key);
      }
      if (detail.text) {
        var wordButton = row.querySelector(".vocabulary-word-button");
        if (wordButton) {
          Array.prototype.slice.call(wordButton.childNodes).forEach(function (node) {
            if (node.nodeType === 3) {
              node.remove();
            }
          });
          wordButton.appendChild(document.createTextNode(detail.text));
        }
      }
    });
  }

  document.body.addEventListener("termUpdated", updateSpans);
  document.body.addEventListener("termUpdated", updateRows);

  function clickIfPresent(selector) {
    var element = document.querySelector(selector);
    if (element) {
      element.click();
    }
  }

  // Reads the status keys chosen in the settings from the page.
  var statusShortcuts = (function () {
    var config = document.getElementById("shortcut-config");
    if (!config) {
      return {};
    }
    var map = {};
    [
      ["data-unknown", "0"],
      ["data-learning", "1"],
      ["data-known", "2"],
      ["data-ignored", "3"]
    ].forEach(function (entry) {
      var configured = config.getAttribute(entry[0]);
      if (configured) {
        map[configured.toLowerCase()] = entry[1];
      }
    });
    return map;
  })();

  // Sentence translation shortcut (Google Translate, German → English).
  var translateShortcut = (function () {
    var config = document.getElementById("shortcut-config");
    if (!config || !hasInteractiveWords()) {
      return "";
    }
    return (config.getAttribute("data-translate") || "").toLowerCase();
  })();

  function openSentenceTranslation(sentence) {
    var text = String(sentence || "").trim();
    if (!text) {
      return false;
    }
    var params = new URLSearchParams();
    params.set("sl", "de");
    params.set("tl", "en");
    params.set("text", text);
    params.set("op", "translate");
    window.open(
      "https://translate.google.com/?" + params.toString(),
      "_blank",
      "noopener"
    );
    return true;
  }

  // The word under the pointer, without having to open the panel for it.
  var hoveredWord = null;
  var WORD_HOVER_SELECTOR = ".word[data-key], [data-frequency-word]";
  document.body.addEventListener("mouseover", function (event) {
    var word =
      event.target && event.target.closest
        ? event.target.closest(WORD_HOVER_SELECTOR)
        : null;
    if (word) {
      hoveredWord = word;
    }
  });
  document.body.addEventListener("mouseout", function (event) {
    var word =
      event.target && event.target.closest
        ? event.target.closest(WORD_HOVER_SELECTOR)
        : null;
    if (
      word &&
      word === hoveredWord &&
      !word.contains(event.relatedTarget)
    ) {
      hoveredWord = null;
    }
  });

  // Quick lookup: press the configured single modifier key (default Left
  // Alt) while hovering a reader word to toggle a read-only popup with its
  // meaning, compound parts and verified separable verb. Reader only.
  var lookupBinding = (function () {
    var config = document.getElementById("shortcut-config");
    if (!config || !hasInteractiveWords()) {
      return null;
    }
    var value = config.getAttribute("data-lookup") || "";
    return value && value !== "off" ? value : null;
  })();

  var lookupPopup = null;
  var lookupOpenKey = null;
  var lookupAnchor = null;
  var lookupCache = {};
  var lookupTogglePendingKeyup = false;

  function ensureLookupPopup() {
    if (lookupPopup) {
      return lookupPopup;
    }
    lookupPopup = document.createElement("div");
    lookupPopup.id = "quick-lookup";
    lookupPopup.className = "quick-lookup";
    lookupPopup.setAttribute("role", "dialog");
    lookupPopup.setAttribute("aria-label", appConfig("msg-quick-lookup", "Quick lookup"));
    lookupPopup.hidden = true;
    document.body.appendChild(lookupPopup);
    return lookupPopup;
  }

  function lookupCacheKey(word) {
    return (
      (word.getAttribute("data-key") || "") +
      "|" +
      (word.getAttribute("data-sentence-index") || "") +
      "|" +
      (word.getAttribute("data-sentence") || "")
    );
  }

  function lookupTextId() {
    var match = window.location.pathname.match(/^\/texts\/(\d+)\/pages\/\d+/);
    return match ? match[1] : null;
  }

  function lookupUrl(word) {
    var params = new URLSearchParams();
    params.set("key", word.getAttribute("data-key") || "");
    params.set("text", word.getAttribute("data-text") || word.textContent || "");
    var sentence = word.getAttribute("data-sentence");
    if (sentence) {
      params.set("sentence", sentence);
    }
    var index = word.getAttribute("data-sentence-index");
    if (index !== null) {
      params.set("sentence_index", index);
    }
    var textId = lookupTextId();
    if (textId) {
      params.set("text_id", textId);
    }
    return "/terms/quick-lookup?" + params.toString();
  }

  function positionLookupPopup() {
    var popup = ensureLookupPopup();
    if (popup.hidden || !lookupAnchor) {
      return;
    }
    var rect = lookupAnchor.getBoundingClientRect();
    var width = Math.min(popup.offsetWidth || 352, window.innerWidth - 16);
    var height = popup.offsetHeight || 0;
    var left = Math.max(8, Math.min(rect.left, window.innerWidth - width - 8));
    var top = rect.bottom + 6;
    if (top + height > window.innerHeight - 8 && rect.top - height - 6 >= 8) {
      top = rect.top - height - 6;
    } else {
      top = Math.min(top, Math.max(8, window.innerHeight - height - 8));
    }
    popup.style.left = left + "px";
    popup.style.top = top + "px";
  }

  function showLookupHtml(html, word) {
    var popup = ensureLookupPopup();
    popup.innerHTML = html;
    if (window.htmx) {
      window.htmx.process(popup);
    }
    lookupAnchor = word;
    lookupOpenKey = word.getAttribute("data-key") || "";
    popup.hidden = false;
    positionLookupPopup();
  }

  function closeQuickLookup() {
    if (!lookupPopup || lookupPopup.hidden) {
      lookupOpenKey = null;
      lookupAnchor = null;
      return false;
    }
    lookupPopup.hidden = true;
    lookupPopup.innerHTML = "";
    lookupOpenKey = null;
    lookupAnchor = null;
    return true;
  }

  function fetchAndShowLookup(word, bypassCache) {
    var cacheKey = lookupCacheKey(word);
    if (!bypassCache && lookupCache[cacheKey]) {
      showLookupHtml(lookupCache[cacheKey], word);
      return;
    }
    fetch(lookupUrl(word), { headers: { "HX-Request": "true" } })
      .then(function (response) {
        return response.ok ? response.text() : null;
      })
      .then(function (html) {
        if (!html) {
          return;
        }
        lookupCache[cacheKey] = html;
        showLookupHtml(html, word);
      })
      .catch(function () {});
  }

  function toggleQuickLookup(word) {
    hideCompoundHover();
    var popup = ensureLookupPopup();
    if (!popup.hidden && lookupOpenKey && word.getAttribute("data-key") === lookupOpenKey) {
      closeQuickLookup();
      return;
    }
    fetchAndShowLookup(word, false);
  }

  // Matches a bare modifier press only: the configured side, no other
  // modifier held. AltGr (Ctrl+Alt) never matches Alt, and a Right Alt
  // binding never matches a Left Alt press (location 0 = unknown side).
  function matchesLookupBinding(event) {
    if (!lookupBinding || event.repeat || event.metaKey) {
      return false;
    }
    if (event.ctrlKey && event.altKey) {
      return false;
    }
    var side = event.location === 2 ? "right" : "left";
    var knownSide = event.location === 1 || event.location === 2;
    if (knownSide && lookupBinding.indexOf(side + "_") !== 0) {
      return false;
    }
    if (lookupBinding.indexOf("alt") >= 0) {
      return event.key === "Alt" && !event.ctrlKey && !event.shiftKey;
    }
    if (lookupBinding.indexOf("ctrl") >= 0) {
      return event.key === "Control" && !event.altKey && !event.shiftKey;
    }
    if (lookupBinding.indexOf("shift") >= 0) {
      return event.key === "Shift" && !event.altKey && !event.ctrlKey;
    }
    return false;
  }

  function handleQuickLookupKey(event) {
    if (!lookupBinding || !matchesLookupBinding(event)) {
      return false;
    }
    var popup = ensureLookupPopup();
    if (!popup.hidden && !hoveredWord) {
      event.preventDefault();
      lookupTogglePendingKeyup = true;
      closeQuickLookup();
      return true;
    }
    if (!hoveredWord) {
      return false;
    }
    event.preventDefault();
    lookupTogglePendingKeyup = true;
    toggleQuickLookup(hoveredWord);
    return true;
  }

  document.addEventListener("keyup", function (event) {
    if (lookupTogglePendingKeyup && matchesLookupBinding(event)) {
      event.preventDefault();
      lookupTogglePendingKeyup = false;
    }
  });

  document.addEventListener("click", function (event) {
    if (!lookupPopup || lookupPopup.hidden) {
      return;
    }
    if (event.target && lookupPopup.contains(event.target)) {
      return;
    }
    closeQuickLookup();
  });

  if (lookupBinding) {
    document.body.addEventListener("click", function (event) {
      var target = event.target;
      if (!target || !target.closest) {
        return;
      }
      if (target.closest("[data-quick-lookup-close]")) {
        closeQuickLookup();
        return;
      }
      if (target.closest("[data-quick-lookup-open]")) {
        closeQuickLookup();
      }
    });
    document.body.addEventListener("termUpdated", function (event) {
      var detail = event.detail || {};
      if (detail.key) {
        Object.keys(lookupCache).forEach(function (cacheKey) {
          if (cacheKey.indexOf(detail.key + "|") === 0) {
            delete lookupCache[cacheKey];
          }
        });
      }
      if (
        lookupPopup &&
        !lookupPopup.hidden &&
        lookupAnchor &&
        detail.key &&
        detail.key === lookupOpenKey
      ) {
        fetchAndShowLookup(lookupAnchor, true);
      }
    });
    window.addEventListener("resize", positionLookupPopup);
    window.addEventListener("scroll", positionLookupPopup, true);
  }

  // Plain-hover compound hint (reader only): after a short dwell on a word
  // without a stored meaning, show its stored compound parts without a
  // modifier key. The hover-meaning setting opts the whole hint out.
  var COMPOUND_HOVER_DELAY = 260;
  var compoundHoverTip = null;
  var compoundHoverTimer = null;
  var compoundHoverWord = null;
  var compoundHoverToken = 0;
  var compoundHoverCache = {};

  function compoundHoverEligible(word) {
    if (!word || !word.classList || !word.classList.contains("word")) {
      return false;
    }
    if (!word.closest(".reader-text[data-hover-compound]")) {
      return false;
    }
    // Words with a stored meaning already use the native hover title.
    if (word.hasAttribute("title")) {
      return false;
    }
    return !!word.getAttribute("data-key");
  }

  function compoundHoverCacheKey(word) {
    return (word.getAttribute("data-key") || "") + "|" + (word.textContent || "");
  }

  function compoundHoverUrl(word) {
    var params = new URLSearchParams();
    params.set("key", word.getAttribute("data-key") || "");
    params.set("text", word.textContent || "");
    return "/terms/compound-hint?" + params.toString();
  }

  function ensureCompoundHoverTip() {
    if (compoundHoverTip) {
      return compoundHoverTip;
    }
    compoundHoverTip = document.createElement("div");
    compoundHoverTip.id = "compound-hover-tip";
    compoundHoverTip.className = "compound-hover-tip";
    compoundHoverTip.setAttribute("role", "tooltip");
    compoundHoverTip.hidden = true;
    document.body.appendChild(compoundHoverTip);
    return compoundHoverTip;
  }

  function positionCompoundHoverTip() {
    if (!compoundHoverTip || compoundHoverTip.hidden || !compoundHoverWord) {
      return;
    }
    var rect = compoundHoverWord.getBoundingClientRect();
    var width = compoundHoverTip.offsetWidth || 0;
    var height = compoundHoverTip.offsetHeight || 0;
    var left = Math.max(8, Math.min(rect.left, window.innerWidth - width - 8));
    var top = rect.bottom + 6;
    if (top + height > window.innerHeight - 8 && rect.top - height - 6 >= 8) {
      top = rect.top - height - 6;
    } else {
      top = Math.min(top, Math.max(8, window.innerHeight - height - 8));
    }
    compoundHoverTip.style.left = left + "px";
    compoundHoverTip.style.top = top + "px";
  }

  function hideCompoundHover() {
    if (compoundHoverTimer) {
      clearTimeout(compoundHoverTimer);
      compoundHoverTimer = null;
    }
    compoundHoverWord = null;
    compoundHoverToken += 1;
    if (compoundHoverTip && !compoundHoverTip.hidden) {
      compoundHoverTip.hidden = true;
      compoundHoverTip.innerHTML = "";
    }
  }

  function showCompoundHoverHtml(html, word) {
    if (compoundHoverWord !== word || !html) {
      return;
    }
    var tip = ensureCompoundHoverTip();
    tip.innerHTML = html;
    tip.hidden = false;
    positionCompoundHoverTip();
  }

  function fetchCompoundHover(word) {
    var cacheKey = compoundHoverCacheKey(word);
    if (Object.prototype.hasOwnProperty.call(compoundHoverCache, cacheKey)) {
      showCompoundHoverHtml(compoundHoverCache[cacheKey], word);
      return;
    }
    var token = compoundHoverToken;
    fetch(compoundHoverUrl(word))
      .then(function (response) {
        if (response.status === 204) {
          return "";
        }
        return response.ok ? response.text() : null;
      })
      .then(function (html) {
        if (html === null) {
          return;
        }
        compoundHoverCache[cacheKey] = html;
        if (token !== compoundHoverToken) {
          return;
        }
        showCompoundHoverHtml(html, word);
      })
      .catch(function () {});
  }

  function scheduleCompoundHover(word) {
    if (lookupPopup && !lookupPopup.hidden) {
      return;
    }
    if (compoundHoverTimer) {
      clearTimeout(compoundHoverTimer);
    }
    compoundHoverWord = word;
    compoundHoverTimer = setTimeout(function () {
      compoundHoverTimer = null;
      if (compoundHoverWord === word) {
        fetchCompoundHover(word);
      }
    }, COMPOUND_HOVER_DELAY);
  }

  document.body.addEventListener("mouseover", function (event) {
    var word =
      event.target && event.target.closest
        ? event.target.closest(".reader-text .word[data-key]")
        : null;
    if (!word || !compoundHoverEligible(word) || compoundHoverWord === word) {
      return;
    }
    scheduleCompoundHover(word);
  });

  document.body.addEventListener("mouseout", function (event) {
    var word =
      event.target && event.target.closest
        ? event.target.closest(".reader-text .word[data-key]")
        : null;
    if (!word || compoundHoverWord !== word) {
      return;
    }
    if (word.contains(event.relatedTarget)) {
      return;
    }
    hideCompoundHover();
  });

  document.addEventListener("click", function () {
    hideCompoundHover();
  });
  document.addEventListener("keydown", function (event) {
    if (event.key === "Escape") {
      hideCompoundHover();
    }
  });
  window.addEventListener("resize", positionCompoundHoverTip);
  window.addEventListener("scroll", hideCompoundHover, true);
  document.body.addEventListener("termUpdated", function (event) {
    var detail = event.detail || {};
    if (!detail.key) {
      return;
    }
    Object.keys(compoundHoverCache).forEach(function (cacheKey) {
      if (cacheKey.indexOf(detail.key + "|") === 0) {
        delete compoundHoverCache[cacheKey];
      }
    });
    if (compoundHoverWord && compoundHoverWord.getAttribute("data-key") === detail.key) {
      hideCompoundHover();
    }
  });

  // Undo toast + Ctrl/Cmd+Z: status changes in the reader are instant, so
  // every change offers an Undo action for a few seconds. The server keeps
  // the last 20 changes, so Ctrl+Z works long after the toast disappears.
  var undoToastEl = null;
  var undoToastTimer = null;

  function hideUndoToast() {
    if (undoToastTimer) {
      clearTimeout(undoToastTimer);
      undoToastTimer = null;
    }
    if (undoToastEl) {
      undoToastEl.remove();
      undoToastEl = null;
    }
  }

  function showUndoToast(label) {
    if (!label) {
      return;
    }
    hideUndoToast();
    var el = document.createElement("div");
    el.className = "undo-toast";
    el.setAttribute("role", "status");
    var span = document.createElement("span");
    span.textContent = label;
    var btn = document.createElement("button");
    btn.type = "button";
    btn.className = "undo-toast-action";
    btn.innerHTML =
      '<svg class="nav-icon" aria-hidden="true" focusable="false" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 14l-4 -4l4 -4" /><path d="M5 10h11a4 4 0 1 1 0 8h-1" /></svg>';
    btn.appendChild(document.createTextNode(appConfig("msg-undo", "Undo")));
    btn.addEventListener("click", function () {
      hideUndoToast();
      doUndoStatus();
    });
    el.appendChild(span);
    el.appendChild(btn);
    document.body.appendChild(el);
    undoToastEl = el;
    undoToastTimer = setTimeout(hideUndoToast, 5000);
  }

  function doUndoStatus() {
    hideUndoToast();
    fetch("/undo", {
      method: "POST",
      headers: { Accept: "application/json" }
    })
      .then(function (response) {
        return response.ok ? response.json() : null;
      })
      .then(function (data) {
        if (!data || !data.undone) {
          return;
        }
        if (!hasInteractiveWords()) {
          window.location.reload();
          return;
        }
        var panel = document.getElementById("term-panel");
        var form = panel ? panel.querySelector("#term-form") : null;
        var match = form
          ? (form.getAttribute("action") || "").match(/^\/terms\/(\d+)$/)
          : null;
        var panelId = match ? match[1] : null;
        var panelRestored = false;
        (data.terms || []).forEach(function (term) {
          applyTermUpdate(term);
          if (panelId && String(term.id) === panelId) {
            panelRestored = true;
          }
        });
        if (panelRestored && form && window.htmx && window.htmx.ajax) {
          var params = new URLSearchParams();
          ["context", "text_id", "sentence", "sentence_index"].forEach(function (name) {
            var input = form.querySelector('input[name="' + name + '"]');
            if (input && input.value !== "") {
              params.set(name, input.value);
            }
          });
          window.htmx.ajax("GET", "/terms/" + panelId + "/panel?" + params.toString(), {
            target: "#term-panel",
            swap: "innerHTML"
          });
        }
      })
      .catch(function () {});
  }

  function quickSetStatus(word, statusValue) {
    if (!word) {
      return;
    }
    var body = new URLSearchParams();
    body.set("key", word.getAttribute("data-key") || "");
    body.set("text", word.getAttribute("data-text") || word.textContent || "");
    body.set("status", statusValue);
    fetch("/terms/quick-status", {
      method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded" },
      body: body.toString()
    })
      .then(function (response) {
        return response.ok ? response.json() : null;
      })
      .then(function (detail) {
        if (!detail) {
          return;
        }
        applyTermUpdate(detail);
        document.body.dispatchEvent(
          new CustomEvent("termUpdated", { detail: detail })
        );
        var form = document.querySelector("#term-panel #term-form");
        if (
          form &&
          detail.id &&
          form.getAttribute("action") === "/terms/" + detail.id
        ) {
          var radio = form.querySelector(
            'input[name="status"][value="' + detail.status_value + '"]'
          );
          if (radio) {
            radio.checked = true;
          }
          document.body.dispatchEvent(
            new CustomEvent("panelStatusChanged", {
              detail: {
                ignored: detail.ignored,
                wasIgnored: detail.was_ignored,
                label: detail.label,
                status: detail.status
              }
            })
          );
        } else {
          showUndoToast(detail.label);
        }
      })
      .catch(function () {});
  }

  function submitTermPanel(form) {
    if (!form) {
      return;
    }
    if (window.htmx && typeof window.htmx.trigger === "function") {
      window.htmx.trigger(form, "submit");
    } else if (typeof form.requestSubmit === "function") {
      form.requestSubmit();
    } else {
      form.submit();
    }
  }

  // Clicking a status saves immediately. Existing terms use a small
  // status-only request; new terms still create the row with the full form.
  document.body.addEventListener("change", function (event) {
    var target = event.target;
    if (!target || target.name !== "status" || target.type !== "radio") {
      return;
    }
    var form = target.form;
    if (!form || form.id !== "term-form") {
      return;
    }
    if (form.hasAttribute("data-status-remote")) {
      return; // HTMX posts the status fieldset on change.
    }
    submitTermPanel(form);
  });

  // Status-only updates do not rebuild the panel. Hide hints when the word
  // becomes Ignored, and reload once when it leaves Ignored so hints return.
  document.body.addEventListener("panelStatusChanged", function (event) {
    var detail = event.detail || {};
    if (detail.label) {
      showUndoToast(detail.label);
    }
    var panel = document.getElementById("term-panel");
    if (!panel) {
      return;
    }
    var hints = panel.querySelector("#panel-hints");
    if (detail.ignored) {
      if (hints) {
        hints.hidden = true;
      }
      return;
    }
    if (detail.wasIgnored) {
      var form = panel.querySelector("#term-form");
      if (!form) {
        return;
      }
      var match = (form.getAttribute("action") || "").match(/^\/terms\/(\d+)$/);
      if (!match) {
        return;
      }
      var params = new URLSearchParams();
      ["context", "text_id", "sentence", "sentence_index"].forEach(function (name) {
        var input = form.querySelector('input[name="' + name + '"]');
        if (input && input.value !== "") {
          params.set(name, input.value);
        }
      });
      var url = "/terms/" + match[1] + "/panel?" + params.toString();
      if (window.htmx && window.htmx.ajax) {
        window.htmx.ajax("GET", url, { target: "#term-panel", swap: "innerHTML" });
      }
      return;
    }
    if (hints) {
      hints.hidden = false;
    }
  });

  // Replaces {count}/{status} in the confirmation rendered by the server
  // in the current language.
  function confirmMessage(form, values) {
    var template = form.getAttribute("data-confirm-template") || "";
    Object.keys(values).forEach(function (key) {
      template = template.split("{" + key + "}").join(values[key]);
    });
    return template;
  }

  document.addEventListener("keydown", function (event) {
    var panel = document.getElementById("term-panel");

    if (event.key === "Escape") {
      if (closeQuickLookup()) {
        event.preventDefault();
        return;
      }
      var layers = escapeLayers.slice().sort(function (left, right) {
        return left.priority - right.priority;
      });
      for (var i = 0; i < layers.length; i++) {
        if (layers[i].handler(event)) {
          event.preventDefault();
          return;
        }
      }
      if (panel) {
        panel.innerHTML = "";
      }
      return;
    }

    var target = event.target;
    if (target && target.tagName && /^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName)) {
      return;
    }
    if (target && target.isContentEditable) {
      return;
    }
    if (
      (event.ctrlKey || event.metaKey) &&
      !event.altKey &&
      !event.shiftKey &&
      !event.repeat &&
      String(event.key || "").toLowerCase() === "z"
    ) {
      event.preventDefault();
      doUndoStatus();
      return;
    }
    if (handleQuickLookupKey(event)) {
      return;
    }
    if (event.ctrlKey || event.metaKey || event.altKey) {
      return;
    }

    if (
      translateShortcut &&
      String(event.key || "").toLowerCase() === translateShortcut
    ) {
      var sentence = "";
      if (hoveredWord) {
        sentence = hoveredWord.getAttribute("data-sentence") || "";
      }
      if (!sentence && panel) {
        var sentenceInput = panel.querySelector('input[name="sentence"]');
        if (sentenceInput) {
          sentence = sentenceInput.value || "";
        }
      }
      if (sentence.trim()) {
        event.preventDefault();
        openSentenceTranslation(sentence);
        return;
      }
    }

    if (event.key === "n" || event.key === "ArrowRight") {
      clickIfPresent("#next-page");
      return;
    }
    if (event.key === "p" || event.key === "ArrowLeft") {
      clickIfPresent("#prev-page");
      return;
    }
    var configuredStatus =
      statusShortcuts[String(event.key || "").toLowerCase()];
    if (configuredStatus !== undefined) {
      event.preventDefault();
      if (hoveredWord) {
        quickSetStatus(hoveredWord, configuredStatus);
        return;
      }
      if (!panel) {
        return;
      }
      var form = panel.querySelector("#term-form") || panel.querySelector("form");
      if (!form) {
        return;
      }
      var radio = form.querySelector(
        'input[name="status"][value="' + configuredStatus + '"]'
      );
      if (radio) {
        // Deliberately no focus: otherwise the next keypress would be ignored
        // as form field input and n/p/←/→ would no longer work.
        radio.checked = true;
        if (form.hasAttribute("data-status-remote")) {
          radio.dispatchEvent(new Event("change", { bubbles: true }));
        } else {
          submitTermPanel(form);
        }
      }
    }
  });

  // Bulk and cleanup actions ask for confirmation inline instead of using
  // window.confirm(). The form is only submitted after the user confirms.
  document.body.addEventListener("submit", function (event) {
    var form = event.target;
    if (!form || !form.hasAttribute) {
      return;
    }
    var isBulk = form.hasAttribute("data-confirm-bulk");
    var isCleanup = form.hasAttribute("data-confirm-cleanup");
    if (!isBulk && !isCleanup) {
      return;
    }
    if (form.getAttribute("data-confirmed") === "true") {
      form.removeAttribute("data-confirmed");
      return;
    }
    event.preventDefault();

    var message;
    if (isBulk) {
      var select = form.querySelector('select[name="status"]');
      if (select && !select.value) {
        select.focus();
        return;
      }
      var label = "";
      if (select && select.selectedIndex >= 0) {
        label = select.options[select.selectedIndex].text;
      }
      message =
        confirmMessage(form, {
          count: form.getAttribute("data-count") || "",
          status: label
        }) || appConfig("msg-bulk-confirm", "");
    } else {
      message =
        confirmMessage(form, { count: form.getAttribute("data-count") || "" }) ||
        appConfig("msg-cleanup-confirm", "");
    }
    showInlineConfirm(form, message);
  });

  function showInlineConfirm(form, message) {
    var open = document.querySelectorAll(".inline-confirm");
    open.forEach(function (box) {
      if (box.parentElement !== form) {
        box.remove();
      }
    });
    var existing = form.querySelector(".inline-confirm");
    if (existing) {
      existing.remove();
    }
    var box = document.createElement("div");
    box.className = "inline-confirm delete-confirm";
    box.setAttribute("role", "alertdialog");
    var text = document.createElement("span");
    text.textContent = message;
    var confirmBtn = document.createElement("button");
    confirmBtn.type = "button";
    confirmBtn.className = "button small danger";
    confirmBtn.textContent = appConfig("label-confirm", "Confirm");
    var cancelBtn = document.createElement("button");
    cancelBtn.type = "button";
    cancelBtn.className = "button small";
    cancelBtn.textContent = appConfig("label-cancel", "Cancel");
    confirmBtn.addEventListener("click", function () {
      form.setAttribute("data-confirmed", "true");
      box.remove();
      if (typeof form.requestSubmit === "function") {
        form.requestSubmit();
      } else {
        form.submit();
      }
    });
    cancelBtn.addEventListener("click", function () {
      box.remove();
    });
    box.appendChild(text);
    box.appendChild(confirmBtn);
    box.appendChild(cancelBtn);
    form.appendChild(box);
    confirmBtn.focus();
  }

  // On narrow screens the panel is below the content; after loading it
  // should become visible if it lies outside the viewport.
  document.body.addEventListener("htmx:afterSwap", function () {
    var panel = document.getElementById("term-panel");
    if (!panel || !panel.firstElementChild) {
      return;
    }
    var narrow =
      window.matchMedia && window.matchMedia("(max-width: 900px)").matches;
    if (!narrow) {
      return;
    }
    var rect = panel.getBoundingClientRect();
    if (rect.top < 0 || rect.bottom > window.innerHeight) {
      panel.scrollIntoView({ behavior: "smooth", block: "start" });
    }
  });

  // The sentence around the clicked word travels to the panel as a query
  // parameter and pre-fills the example sentence there. This works for new and
  // for existing vocabulary entries without their own example sentence.
  document.body.addEventListener("htmx:configRequest", function (event) {
    var detail = event.detail || {};
    if (String(detail.verb || "").toLowerCase() !== "get") {
      return;
    }
    var element = detail.elt;
    if (!element || !element.closest) {
      return;
    }
    var word = element.closest(".word[data-sentence]");
    if (!word) {
      return;
    }
    var sentence = word.getAttribute("data-sentence") || "";
    if (!sentence || !detail.parameters) {
      return;
    }
    detail.parameters.sentence = sentence;
    var sentenceIndex = word.getAttribute("data-sentence-index");
    if (sentenceIndex !== null) {
      detail.parameters.sentence_index = sentenceIndex;
    }
  });

  // Chapter sidebar: the toolbar Contents button toggles the left chapter
  // column. The choice persists like the other reader preferences; the
  // current chapter is scrolled into view when opening.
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
  })();

  // Vocabulary search runs after a short pause when at least two characters
  // are present. The filter form itself is not swapped, so focus and caret stay.
  (function initVocabularyLiveSearch() {
    var form = document.querySelector("form[data-vocabulary-filters]");
    if (!form || !window.htmx) {
      return;
    }
    var input = form.querySelector('input[name="q"]');
    if (!input) {
      return;
    }
    var timer = null;

    function trigger() {
      window.htmx.trigger(form, "vocabulary-search");
    }

    input.addEventListener("input", function () {
      clearTimeout(timer);
      var value = input.value.trim();
      if (value.length === 1) {
        return;
      }
      if (value.length === 0) {
        trigger();
        return;
      }
      timer = setTimeout(trigger, 400);
    });

    form.addEventListener("submit", function () {
      clearTimeout(timer);
    });

    form.addEventListener("change", function (event) {
      if (event.target && event.target.tagName === "SELECT") {
        clearTimeout(timer);
      }
    });
  })();

  // Base-word autocomplete for the reader and vocabulary "Base word" inputs.
  // After a short pause, existing base words matching the prefix are fetched
  // and offered in a small listbox. Delegated events keep it working when
  // HTMX swaps in a fresh term panel.
  (function initBaseSuggestions() {
    var MIN_CHARS = 2;
    var MAX_SUGGESTIONS = 3;
    var DEBOUNCE_MS = 250;
    var CACHE_LIMIT = 40;
    var cache = {};
    var cacheOrder = [];
    var popup = null;
    var activeInput = null;
    var items = [];
    var activeIndex = -1;
    var timer = null;
    var controller = null;
    var requestSeq = 0;
    var nextListId = 0;

    function isSuggestInput(target) {
      if (!target || !target.closest) {
        return null;
      }
      return target.closest("input[data-base-suggest]");
    }

    function close() {
      if (timer) {
        clearTimeout(timer);
        timer = null;
      }
      if (controller) {
        try {
          controller.abort();
        } catch (error) {}
        controller = null;
      }
      requestSeq += 1;
      if (popup) {
        popup.remove();
        popup = null;
      }
      if (activeInput) {
        activeInput.setAttribute("aria-expanded", "false");
        activeInput.removeAttribute("aria-activedescendant");
        activeInput.removeAttribute("aria-controls");
        activeInput = null;
      }
      items = [];
      activeIndex = -1;
    }

    function positionPopup() {
      if (!popup || !activeInput) {
        return;
      }
      var rect = activeInput.getBoundingClientRect();
      var width = Math.min(Math.max(rect.width, 190), window.innerWidth - 16);
      var left = Math.max(8, Math.min(rect.left, window.innerWidth - width - 8));
      popup.style.left = left + "px";
      popup.style.top = rect.bottom + 4 + "px";
      popup.style.width = width + "px";
    }

    function ensurePopup(input) {
      if (!popup) {
        popup = document.createElement("div");
        popup.className = "base-suggestions";
        popup.id = "base-suggestions-" + ++nextListId;
        popup.setAttribute("role", "listbox");
        popup.hidden = true;
        popup.addEventListener("mousedown", function (event) {
          // Keep focus in the input so selecting an entry does not blur first.
          event.preventDefault();
        });
        popup.addEventListener("click", function (event) {
          var option =
            event.target && event.target.closest
              ? event.target.closest("[data-base-suggestion-index]")
              : null;
          if (!option || !activeInput) {
            return;
          }
          var index = parseInt(
            option.getAttribute("data-base-suggestion-index"),
            10
          );
          if (items[index]) {
            choose(activeInput, items[index].text);
          }
        });
        document.body.appendChild(popup);
      }
      activeInput = input;
      input.setAttribute("role", "combobox");
      input.setAttribute("aria-autocomplete", "list");
      input.setAttribute("aria-expanded", "true");
      input.setAttribute("aria-controls", popup.id);
      positionPopup();
      return popup;
    }

    function choose(input, value) {
      input.value = value;
      close();
      input.focus();
      try {
        input.setSelectionRange(value.length, value.length);
      } catch (error) {}
    }

    function setActive(index) {
      if (!items.length) {
        activeIndex = -1;
        return;
      }
      activeIndex = ((index % items.length) + items.length) % items.length;
      if (!popup || !activeInput) {
        return;
      }
      popup
        .querySelectorAll("[data-base-suggestion-index]")
        .forEach(function (option) {
          var optionIndex = parseInt(
            option.getAttribute("data-base-suggestion-index"),
            10
          );
          var isActive = optionIndex === activeIndex;
          option.classList.toggle("is-active", isActive);
          option.setAttribute("aria-selected", isActive ? "true" : "false");
          if (isActive) {
            activeInput.setAttribute("aria-activedescendant", option.id);
            if (option.scrollIntoView) {
              option.scrollIntoView({ block: "nearest" });
            }
          }
        });
    }

    function render(input, suggestions) {
      var list = ensurePopup(input);
      list.innerHTML = "";
      items = suggestions;
      activeIndex = -1;
      if (!suggestions.length) {
        var empty = document.createElement("div");
        empty.className = "base-suggestion-empty";
        empty.setAttribute("role", "status");
        empty.textContent = appConfig(
          "msg-base-suggest-empty",
          "No matching base words"
        );
        list.appendChild(empty);
        list.hidden = false;
        positionPopup();
        return;
      }
      suggestions.forEach(function (suggestion, index) {
        var option = document.createElement("button");
        option.type = "button";
        option.className = "base-suggestion";
        option.id = list.id + "-option-" + index;
        option.setAttribute("role", "option");
        option.setAttribute("aria-selected", "false");
        option.setAttribute("data-base-suggestion-index", String(index));
        option.setAttribute("tabindex", "-1");
        var word = document.createElement("span");
        word.className = "base-suggestion-word";
        word.textContent = suggestion.text;
        option.appendChild(word);
        var metaText = suggestion.meaning || suggestion.pos_label || "";
        if (metaText) {
          var meta = document.createElement("span");
          meta.className = "base-suggestion-meta";
          meta.textContent = metaText;
          option.appendChild(meta);
        }
        list.appendChild(option);
      });
      list.hidden = false;
      positionPopup();
    }

    function remember(query, suggestions) {
      if (!Object.prototype.hasOwnProperty.call(cache, query)) {
        cacheOrder.push(query);
        if (cacheOrder.length > CACHE_LIMIT) {
          delete cache[cacheOrder.shift()];
        }
      }
      cache[query] = suggestions;
    }

    function load(input, query) {
      var cacheKey = query.toLowerCase();
      if (cache[cacheKey]) {
        render(input, cache[cacheKey]);
        return;
      }
      var seq = ++requestSeq;
      if (controller) {
        try {
          controller.abort();
        } catch (error) {}
      }
      controller =
        typeof AbortController === "function" ? new AbortController() : null;
      var options = { headers: { "HX-Request": "true" } };
      if (controller) {
        options.signal = controller.signal;
      }
      fetch("/terms/base-suggestions?q=" + encodeURIComponent(query), options)
        .then(function (response) {
          return response.ok ? response.json() : [];
        })
        .then(function (data) {
          if (seq !== requestSeq) {
            return;
          }
          var suggestions = (Array.isArray(data) ? data : []).slice(
            0,
            MAX_SUGGESTIONS
          );
          remember(cacheKey, suggestions);
          if (activeInput !== input && document.activeElement !== input) {
            return;
          }
          render(input, suggestions);
        })
        .catch(function () {});
    }

    function schedule(input) {
      var value = input.value.trim();
      close();
      if (value.length < MIN_CHARS) {
        return;
      }
      timer = setTimeout(function () {
        timer = null;
        if (document.body.contains(input)) {
          load(input, value);
        }
      }, DEBOUNCE_MS);
    }

    document.addEventListener("input", function (event) {
      var input = isSuggestInput(event.target);
      if (!input) {
        return;
      }
      schedule(input);
    });

    // Capture phase so Escape closes only the suggestions, not the panel.
    document.addEventListener(
      "keydown",
      function (event) {
        var input = isSuggestInput(event.target);
        if (!input || !popup || activeInput !== input || popup.hidden) {
          return;
        }
        if (event.key === "ArrowDown" || event.key === "ArrowUp") {
          event.preventDefault();
          event.stopPropagation();
          if (!items.length) {
            return;
          }
          var nextIndex;
          if (event.key === "ArrowDown") {
            nextIndex = activeIndex < 0 ? 0 : activeIndex + 1;
          } else {
            nextIndex = activeIndex < 0 ? items.length - 1 : activeIndex - 1;
          }
          setActive(nextIndex);
          return;
        }
        if (event.key === "Enter" && activeIndex >= 0 && items[activeIndex]) {
          event.preventDefault();
          event.stopPropagation();
          choose(input, items[activeIndex].text);
          return;
        }
        if (event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          close();
        }
      },
      true
    );

    document.addEventListener("mousedown", function (event) {
      if (!popup || !activeInput) {
        return;
      }
      if (event.target === activeInput || popup.contains(event.target)) {
        return;
      }
      close();
    });

    document.body.addEventListener("htmx:beforeSwap", close);
    document.body.addEventListener("htmx:afterSwap", close);
    window.addEventListener("resize", close);
    window.addEventListener("scroll", positionPopup, true);
  })();

  // Select-all control for the Analyze table. Delegation keeps it working
  // after HTMX swaps the results when a filter changes.
  document.body.addEventListener("change", function (event) {
    var all = event.target;
    if (!all || !all.matches || !all.matches("[data-analyze-select-all]")) {
      return;
    }
    document
      .querySelectorAll('input[name="selected"][form="analyze-bulk"]')
      .forEach(function (box) {
        box.checked = all.checked;
      });
  });

  // Study List scope picker: choosing a book switches to that book's scope
  // (the empty choice returns to the whole library). The form still submits
  // normally without JavaScript.
  document.body.addEventListener("change", function (event) {
    var select = event.target;
    if (!select || !select.matches || !select.matches("[data-study-book-select]")) {
      return;
    }
    if (select.form) {
      select.form.submit();
    }
  });

  // Analyze page: remember the last-used filters per book and restore
  // them on load when the URL carries no filters of its own.
  (function initAnalyzeFilters() {
    var form = document.getElementById("analyze-filters");
    if (!form) {
      return;
    }
    var storageKey = "wordbytes.analyze." + form.dataset.textId;
    var fields = ["status", "min", "names", "limit"];
    function readValues() {
      var values = {};
      fields.forEach(function (name) {
        var field = form.elements[name];
        if (field) {
          values[name] = field.value;
        }
      });
      return values;
    }
    form.addEventListener("change", function () {
      try {
        localStorage.setItem(storageKey, JSON.stringify(readValues()));
      } catch (error) {
        // Storage unavailable (private mode): filters simply do not persist.
      }
    });
    if (window.location.search) {
      return;
    }
    var saved = null;
    try {
      saved = JSON.parse(localStorage.getItem(storageKey) || "null");
    } catch (error) {
      saved = null;
    }
    if (!saved) {
      return;
    }
    function restore() {
      fields.forEach(function (name) {
        var field = form.elements[name];
        if (field && saved[name] != null) {
          field.value = saved[name];
        }
      });
      // Reload just the results fragment with the restored values. A
      // synthetic change event is unreliable here: HTMX only attaches
      // its form listeners on DOMContentLoaded, around the same time.
      var target = document.getElementById("analyze-results");
      if (!target) {
        return;
      }
      var values = readValues();
      var params = new URLSearchParams();
      if (form.dataset.textId) {
        params.set("book", form.dataset.textId);
      }
      fields.forEach(function (name) {
        if (values[name] != null) {
          params.set(name, values[name]);
        }
      });
      var url = form.getAttribute("action") + "?" + params.toString();
      fetch(url, { headers: { "HX-Request": "true" } })
        .then(function (response) {
          return response.text();
        })
        .then(function (html) {
          target.innerHTML = html;
          if (window.htmx) {
            window.htmx.process(target);
          }
          history.replaceState(null, "", url);
        })
        .catch(function () {
          // Leave the server-rendered list in place on network errors.
        });
    }
    if (document.readyState === "loading") {
      document.addEventListener("DOMContentLoaded", restore);
    } else {
      restore();
    }
  })();

  // Theme choice on the settings page: System / Light / Dark. The
  // actual application already happens in the <head>; here only the
  // stored choice is mirrored into the radios and changes are saved.
  (function initThemeChoice() {
    var group = document.querySelector("[data-theme-choice]");
    if (!group) {
      return;
    }
    var radios = group.querySelectorAll('input[name="theme"]');
    var preference = readThemePreference();
    radios.forEach(function (radio) {
      radio.checked = radio.value === preference;
      radio.addEventListener("change", function () {
        if (!radio.checked) {
          return;
        }
        setThemePreference(radio.value);
      });
    });
  })();


  // Language choice applies immediately, like the theme choice: selecting
  // a radio submits the form (the Save button only shows without JS).
  (function initInstantLanguage() {
    var form = document.querySelector("[data-instant-language]");
    if (!form) {
      return;
    }
    form.addEventListener("change", function (event) {
      var target = event.target;
      if (!target || target.name !== "lang" || target.type !== "radio") {
        return;
      }
      if (typeof form.requestSubmit === "function") {
        form.requestSubmit();
      } else {
        form.submit();
      }
    });
  })();

  // The hover-meaning checkbox applies immediately too: toggling it
  // submits the form (the Save button only shows without JS).
  (function initInstantHoverMeaning() {
    var form = document.querySelector("[data-instant-hover-meaning]");
    if (!form) {
      return;
    }
    form.addEventListener("change", function (event) {
      var target = event.target;
      if (!target || target.name !== "hover_meaning" || target.type !== "checkbox") {
        return;
      }
      if (typeof form.requestSubmit === "function") {
        form.requestSubmit();
      } else {
        form.submit();
      }
    });
  })();

  // The violet-underline multiplier applies immediately too: leaving the
  // field submits the form (the Save button only shows without JS). An empty
  // field is left alone so clearing it to retype does not bounce to an error.
  (function initInstantStretch() {
    var form = document.querySelector("[data-instant-stretch]");
    if (!form) {
      return;
    }
    form.addEventListener("change", function (event) {
      var target = event.target;
      if (!target || target.name !== "multiplier") {
        return;
      }
      if (!target.value || !target.value.trim()) {
        return;
      }
      if (typeof form.requestSubmit === "function") {
        form.requestSubmit();
      } else {
        form.submit();
      }
    });
  })();

  // Dictionary templates: the "+" button appends one empty template row (up
  // to the configured limit) so unused boxes do not take up space. Remove
  // buttons renumber the active radios and fall back to the first remaining
  // row when the active one is removed.
  (function initDictionaryTemplates() {
    var list = document.querySelector("[data-dictionary-templates]");
    if (!list) {
      return;
    }
    var form = list.closest ? list.closest("form") : null;
    var rowTemplate = form ? form.querySelector("template[data-dictionary-row-template]") : null;
    var addButton = form ? form.querySelector("[data-dictionary-add]") : null;
    if (!form || !rowTemplate || !addButton) {
      return;
    }
    var max = parseInt(list.getAttribute("data-max-templates") || "5", 10);
    if (!isFinite(max) || max < 1) {
      max = 5;
    }

    function rows() {
      return Array.prototype.slice.call(list.querySelectorAll("[data-dictionary-row]"));
    }

    function sync() {
      var all = rows();
      all.forEach(function (row, index) {
        var radio = row.querySelector('input[name="dictionary_active"]');
        if (radio) {
          radio.value = String(index);
        }
        var remove = row.querySelector("[data-dictionary-remove]");
        if (remove) {
          remove.hidden = all.length <= 1;
        }
      });
      addButton.hidden = all.length >= max;
      addButton.disabled = all.length >= max;
    }

    addButton.addEventListener("click", function () {
      if (rows().length >= max) {
        sync();
        return;
      }
      var fragment = rowTemplate.content.cloneNode(true);
      var row = fragment.querySelector("[data-dictionary-row]");
      if (!row) {
        return;
      }
      var radio = row.querySelector('input[name="dictionary_active"]');
      if (radio) {
        radio.checked = false;
      }
      list.appendChild(fragment);
      sync();
      var input = row.querySelector('input[name="dictionary_template"]');
      if (input) {
        input.focus();
      }
    });

    list.addEventListener("click", function (event) {
      var target = event.target;
      var button = target && target.closest ? target.closest("[data-dictionary-remove]") : null;
      if (!button || !list.contains(button)) {
        return;
      }
      var all = rows();
      if (all.length <= 1) {
        return;
      }
      var row = button.closest ? button.closest("[data-dictionary-row]") : null;
      if (!row) {
        return;
      }
      var wasActive = !!row.querySelector('input[name="dictionary_active"]:checked');
      row.remove();
      var remaining = rows();
      if (wasActive && remaining.length) {
        var fallback = remaining[0].querySelector('input[name="dictionary_active"]');
        if (fallback) {
          fallback.checked = true;
        }
      }
      sync();
    });

    sync();
  })();

  // Shortcuts apply immediately once a complete, valid set is captured:
  // every status key filled, distinct, and not the reserved n/p. Incomplete
  // or duplicate selections stay in the form until fixed (or submitted with
  // the no-JS Save button, which shows the server validation message).
  function submitShortcutsIfComplete(form) {
    if (!form || !form.hasAttribute("data-instant-shortcuts")) {
      return;
    }
    var seen = {};
    var complete = true;
    form.querySelectorAll("[data-key-capture]").forEach(function (field) {
      var value = (field.value || "").trim().toLowerCase();
      if (value.length !== 1 || value === "n" || value === "p" || seen[value]) {
        complete = false;
      }
      seen[value] = true;
    });
    if (!complete) {
      return;
    }
    if (typeof form.requestSubmit === "function") {
      form.requestSubmit();
    } else {
      form.submit();
    }
  }

  // Shortcut fields are key-capture widgets: click one, then press a
  // letter or digit. Typing/pasting is replaced by the captured key, and
  // Backspace clears the field so the next key can be captured.
  (function initShortcutCapture() {
    var inputs = Array.prototype.slice.call(
      document.querySelectorAll("[data-key-capture]")
    );
    if (!inputs.length) {
      return;
    }
    inputs.forEach(function (input, index) {
      input.readOnly = true;
      input.addEventListener("keydown", function (event) {
        if (event.key === "Tab" || event.metaKey || event.ctrlKey || event.altKey) {
          return;
        }
        if (event.key === "Backspace" || event.key === "Delete") {
          event.preventDefault();
          input.value = "";
          return;
        }
        if (event.key.length !== 1 || !/[a-zA-Z0-9]/.test(event.key)) {
          event.preventDefault();
          return;
        }
        event.preventDefault();
        input.value = event.key.toLowerCase();
        submitShortcutsIfComplete(input.closest ? input.closest("form") : null);
        var next = inputs[index + 1];
        if (next) {
          next.focus();
        } else {
          input.blur();
        }
      });
      input.addEventListener("paste", function (event) {
        event.preventDefault();
      });
    });
  })();

  // Quick-lookup modifier field: click it, then press Alt, Ctrl or Shift
  // alone. The side (Left/Right) comes from KeyboardEvent.location.
  // Backspace/Delete stores "off" in the hidden sibling input.
  (function initModifierCapture() {
    var inputs = Array.prototype.slice.call(
      document.querySelectorAll("[data-modifier-capture]")
    );
    if (!inputs.length) {
      return;
    }
    var labels = {
      off: appConfig("mod-off", "Off"),
      left_alt: appConfig("mod-left-alt", "Left Alt"),
      right_alt: appConfig("mod-right-alt", "Right Alt"),
      left_ctrl: appConfig("mod-left-ctrl", "Left Ctrl"),
      right_ctrl: appConfig("mod-right-ctrl", "Right Ctrl"),
      left_shift: appConfig("mod-left-shift", "Left Shift"),
      right_shift: appConfig("mod-right-shift", "Right Shift")
    };
    inputs.forEach(function (input) {
      input.readOnly = true;
      var label = input.closest ? input.closest("label") : null;
      var hidden = label ? label.querySelector("[data-modifier-value]") : null;
      function store(code) {
        if (hidden) {
          hidden.value = code;
        }
        input.value = labels[code] || code;
      }
      input.addEventListener("keydown", function (event) {
        if (event.key === "Tab" || event.metaKey) {
          return;
        }
        event.preventDefault();
        if (event.key === "Backspace" || event.key === "Delete") {
          store("off");
          submitShortcutsIfComplete(input.closest ? input.closest("form") : null);
          return;
        }
        var name = null;
        if (event.key === "Alt") {
          name = "alt";
        } else if (event.key === "Control") {
          name = "ctrl";
        } else if (event.key === "Shift") {
          name = "shift";
        }
        if (!name || event.repeat) {
          return;
        }
        var side = event.location === 2 ? "right" : "left";
        store(side + "_" + name);
        submitShortcutsIfComplete(input.closest ? input.closest("form") : null);
        input.blur();
      });
      input.addEventListener("paste", function (event) {
        event.preventDefault();
      });
    });
  })();

  // Vocabulary Frequency page: cached client-side search/status filtering over the
  // ~10,000 ranked words, delegated term-panel opening, and status updates.
  (function initFrequencyPage() {
    var list = document.querySelector("[data-frequency-list]");
    if (!list) {
      return;
    }
    var searchInput = document.querySelector("[data-frequency-search]");
    var visibleCount = document.querySelector("[data-frequency-visible]");
    var filterButtons = Array.prototype.slice.call(
      document.querySelectorAll("[data-status-filter]")
    );
    var countEls = {};
    document.querySelectorAll("[data-frequency-count]").forEach(function (el) {
      countEls[el.getAttribute("data-frequency-count")] = el;
    });
    var groups = Array.prototype.slice
      .call(list.querySelectorAll("[data-frequency-group]"))
      .map(function (groupEl) {
        var words = Array.prototype.slice
          .call(groupEl.querySelectorAll("[data-frequency-word]"))
          .map(function (el) {
            return {
              el: el,
              status: el.getAttribute("data-status") || "unknown",
              haystack: (
                (el.getAttribute("data-key") || "") +
                " " +
                (el.getAttribute("data-text") || "")
              ).toLowerCase()
            };
          });
        return { el: groupEl, words: words };
      });
    var currentStatus = "all";
    var raf =
      window.requestAnimationFrame ||
      function (callback) {
        return window.setTimeout(callback, 16);
      };
    var pending = false;

    function computeCounts() {
      var counts = {
        all: 0,
        unknown: 0,
        learning: 0,
        known: 0,
        ignored: 0
      };
      groups.forEach(function (group) {
        group.words.forEach(function (word) {
          counts.all += 1;
          if (counts[word.status] !== undefined) {
            counts[word.status] += 1;
          }
        });
      });
      Object.keys(counts).forEach(function (key) {
        if (countEls[key]) {
          countEls[key].textContent = counts[key].toLocaleString();
        }
      });
    }

    function applyFilters() {
      var query = searchInput
        ? searchInput.value.trim().toLowerCase()
        : "";
      var totalVisible = 0;
      groups.forEach(function (group) {
        var visible = 0;
        group.words.forEach(function (word) {
          var show =
            (currentStatus === "all" || word.status === currentStatus) &&
            (!query || word.haystack.indexOf(query) !== -1);
          if (word.el.hidden !== !show) {
            word.el.hidden = !show;
          }
          if (show) {
            visible += 1;
          }
        });
        var hideGroup = visible === 0;
        if (group.el.hidden !== hideGroup) {
          group.el.hidden = hideGroup;
        }
        totalVisible += visible;
      });
      if (visibleCount) {
        visibleCount.textContent = totalVisible.toLocaleString();
      }
    }

    function scheduleApply() {
      if (pending) {
        return;
      }
      pending = true;
      raf(function () {
        pending = false;
        applyFilters();
      });
    }

    if (searchInput) {
      searchInput.addEventListener("input", scheduleApply);
    }
    filterButtons.forEach(function (button) {
      button.addEventListener("click", function () {
        currentStatus = button.getAttribute("data-status-filter") || "all";
        filterButtons.forEach(function (other) {
          other.classList.toggle(
            "is-active",
            other.getAttribute("data-status-filter") === currentStatus
          );
        });
        scheduleApply();
      });
    });

    list.addEventListener("click", function (event) {
      var button =
        event.target && event.target.closest
          ? event.target.closest("[data-frequency-word]")
          : null;
      if (!button || !list.contains(button)) {
        return;
      }
      var selected = list.querySelector(".frequency-word.is-selected");
      if (selected) {
        selected.classList.remove("is-selected");
      }
      button.classList.add("is-selected");
      var url = button.getAttribute("data-panel-url");
      if (url && window.htmx && window.htmx.ajax) {
        window.htmx.ajax("GET", url, {
          target: "#term-panel",
          swap: "innerHTML"
        });
      }
    });

    document.body.addEventListener("termUpdated", function (event) {
      var detail = event.detail || {};
      if (!detail.key || !detail.status) {
        return;
      }
      var statusKey = String(detail.status).replace(/^status-/, "");
      var changed = false;
      groups.forEach(function (group) {
        group.words.forEach(function (word) {
          if (word.el.getAttribute("data-key") !== detail.key) {
            return;
          }
          word.status = statusKey;
          word.el.classList.remove(
            "status-unknown",
            "status-learning",
            "status-known",
            "status-ignored"
          );
          word.el.classList.add(detail.status);
          word.el.setAttribute("data-status", statusKey);
          var meaning = word.el.getAttribute("data-meaning") || "";
          word.el.setAttribute("title", meaning || detail.label || "");
          changed = true;
        });
      });
      if (changed) {
        computeCounts();
        scheduleApply();
      }
    });

    // Starting-level presets and 500-word block actions: inline confirmation,
    // Unknown-only status update, then live grid/status colors/counts.
    var frequencyLevels = document.querySelector("[data-frequency-levels]");
    var frequencyI18n = document.querySelector("[data-frequency-i18n]");
    var confirmTemplate = document.querySelector("[data-frequency-confirm-template]");
    var activeConfirm = null;
    var frequencyToastEl = null;
    var frequencyToastTimer = null;

    function frequencyMessage(name) {
      return frequencyI18n
        ? frequencyI18n.getAttribute("data-msg-" + name) || ""
        : "";
    }

    function formatFrequencyMessage(name, count) {
      return frequencyMessage(name)
        .split("{count}")
        .join(Number(count || 0).toLocaleString());
    }

    function hideFrequencyToast() {
      if (frequencyToastTimer) {
        clearTimeout(frequencyToastTimer);
        frequencyToastTimer = null;
      }
      if (frequencyToastEl) {
        frequencyToastEl.remove();
        frequencyToastEl = null;
      }
    }

    function showFrequencyToast(message) {
      if (!message) {
        return;
      }
      hideFrequencyToast();
      var el = document.createElement("div");
      el.className = "undo-toast frequency-toast";
      el.setAttribute("role", "status");
      el.setAttribute("aria-live", "polite");
      el.textContent = message;
      document.body.appendChild(el);
      frequencyToastEl = el;
      frequencyToastTimer = setTimeout(hideFrequencyToast, 4000);
    }

    function closeFrequencyConfirm() {
      if (activeConfirm) {
        activeConfirm.remove();
        activeConfirm = null;
      }
    }

    function scopeBody(trigger) {
      var body = new URLSearchParams();
      if (trigger.hasAttribute("data-cutoff")) {
        body.set("cutoff", trigger.getAttribute("data-cutoff") || "");
      } else {
        body.set("block", trigger.getAttribute("data-block-index") || "");
      }
      return body.toString();
    }

    function confirmSlotFor(trigger) {
      if (trigger.hasAttribute("data-mark-block")) {
        var group = trigger.closest(".frequency-group");
        return group ? group.querySelector("[data-frequency-confirm-slot]") : null;
      }
      return frequencyLevels
        ? frequencyLevels.querySelector("[data-frequency-confirm-slot]")
        : null;
    }

    function applyFrequencyMark(trigger, panel) {
      var buttons = Array.prototype.slice.call(panel.querySelectorAll("button"));
      buttons.forEach(function (button) {
        button.disabled = true;
      });
      fetch("/vocabulary/frequency/mark-known", {
        method: "POST",
        headers: { "Content-Type": "application/x-www-form-urlencoded" },
        body: scopeBody(trigger)
      })
        .then(function (response) {
          return response.ok ? response.json() : null;
        })
        .then(function (data) {
          if (!data) {
            buttons.forEach(function (button) {
              button.disabled = false;
            });
            showFrequencyToast(frequencyMessage("error-mark"));
            return;
          }
          var keys = {};
          (data.keys || []).forEach(function (key) {
            keys[key] = true;
          });
          groups.forEach(function (group) {
            group.words.forEach(function (word) {
              if (!keys[word.el.getAttribute("data-key") || ""]) {
                return;
              }
              word.status = "known";
              word.el.classList.remove(
                "status-unknown",
                "status-learning",
                "status-known",
                "status-ignored"
              );
              word.el.classList.add("status-known");
              word.el.setAttribute("data-status", "known");
              var meaning = word.el.getAttribute("data-meaning") || "";
              word.el.setAttribute("title", meaning || frequencyMessage("label-known"));
            });
          });
          closeFrequencyConfirm();
          computeCounts();
          scheduleApply();
          var marked = Number(data.base_words || 0);
          if (marked === 0) {
            showFrequencyToast(frequencyMessage("marked-none"));
          } else {
            showFrequencyToast(
              formatFrequencyMessage(marked === 1 ? "marked-one" : "marked-other", marked)
            );
          }
        })
        .catch(function () {
          buttons.forEach(function (button) {
            button.disabled = false;
          });
          showFrequencyToast(frequencyMessage("error-mark"));
        });
    }

    function openFrequencyConfirm(trigger) {
      if (!confirmTemplate || !confirmTemplate.content) {
        return;
      }
      closeFrequencyConfirm();
      var body = scopeBody(trigger);
      fetch("/vocabulary/frequency/mark-known/preview", {
        method: "POST",
        headers: { "Content-Type": "application/x-www-form-urlencoded" },
        body: body
      })
        .then(function (response) {
          return response.ok ? response.json() : null;
        })
        .then(function (data) {
          if (!data) {
            showFrequencyToast(frequencyMessage("error-preview"));
            return;
          }
          var slot = confirmSlotFor(trigger);
          if (!slot) {
            return;
          }
          var fragment = confirmTemplate.content.cloneNode(true);
          var panel = fragment.querySelector("[data-frequency-confirm]");
          if (!panel) {
            return;
          }
          panel.querySelector("[data-confirm-title]").textContent =
            trigger.getAttribute("data-mark-label") || "";
          var count = Number(data.base_words || 0);
          panel.querySelector("[data-confirm-count]").textContent =
            formatFrequencyMessage(count === 1 ? "base-one" : "base-other", count);
          var apply = panel.querySelector("[data-confirm-apply]");
          if (count <= 0) {
            apply.disabled = true;
          }
          apply.addEventListener("click", function () {
            applyFrequencyMark(trigger, panel);
          });
          panel.querySelector("[data-confirm-cancel]").addEventListener("click", closeFrequencyConfirm);
          slot.appendChild(panel);
          activeConfirm = panel;
        })
        .catch(function () {
          showFrequencyToast(frequencyMessage("error-preview"));
        });
    }

    if (frequencyLevels) {
      frequencyLevels.querySelectorAll("[data-mark-preset]").forEach(function (button) {
        button.addEventListener("click", function () {
          openFrequencyConfirm(button);
        });
      });
    }
    document.querySelectorAll("[data-mark-block]").forEach(function (button) {
      button.addEventListener("click", function () {
        openFrequencyConfirm(button);
      });
    });
    document.addEventListener("keydown", function (event) {
      if (event.key === "Escape" && activeConfirm) {
        closeFrequencyConfirm();
      }
    });

    computeCounts();
  })();

  // Lab review card: multiple-choice feedback and keyboard shortcuts
  // (Space toggles the answer, 1-4 grades once revealed).
  (function initReviewCard() {
    var card = document.querySelector("[data-review-card]");
    if (!card) {
      return;
    }
    var details = card.querySelector("[data-review-reveal]");

    card.querySelectorAll("[data-review-choice]").forEach(function (choice) {
      choice.addEventListener("click", function () {
        var all = card.querySelectorAll("[data-review-choice]");
        all.forEach(function (button) {
          button.disabled = true;
          button.classList.remove("is-selected");
          if (button.getAttribute("data-correct") === "true") {
            button.classList.add("is-correct");
          }
        });
        choice.classList.add("is-selected");
        if (choice.getAttribute("data-correct") !== "true") {
          choice.classList.add("is-wrong");
        }
        if (details && !details.open) {
          details.open = true;
        }
      });
    });

    document.addEventListener("keydown", function (event) {
      var todayCard = document.querySelector("[data-review-card]");
      if (!todayCard) {
        return;
      }
      var target = event.target;
      if (target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.tagName === "SELECT" || target.isContentEditable)) {
        return;
      }
      if (event.ctrlKey || event.metaKey || event.altKey) {
        return;
      }
      var todayDetails = todayCard.querySelector("[data-review-reveal]");
      if (event.key === " " && !event.repeat) {
        if (target && target.closest && target.closest("button, a, summary")) {
          return;
        }
        if (todayDetails) {
          event.preventDefault();
          todayDetails.open = !todayDetails.open;
          var summary = todayDetails.querySelector("summary");
          if (summary) {
            summary.focus();
          }
        }
        return;
      }
      if (["1", "2", "3", "4"].indexOf(event.key) >= 0) {
        if (!todayDetails || !todayDetails.open) {
          return;
        }
        var button = todayCard.querySelector('[data-review-grade] button[value="' + event.key + '"]');
        if (button) {
          event.preventDefault();
          button.click();
        }
      }
    });
  })();

  // Import can run lemmatization by default and may take a few minutes:
  // when the large model is installed, ask which model to use first, then
  // disable the submit button and show a busy label/status while importing.
  (function initImportForm() {
    var form = document.querySelector("[data-import-form]");
    if (!form) {
      return;
    }
    var dialog = document.querySelector("[data-model-dialog]");
    var modelInput = form.querySelector("[data-model-input]");
    var needsModelChoice = form.getAttribute("data-large-model-available") === "true";
    var lemmatize = form.querySelector('input[name="lemmatize"]');

    if (dialog && needsModelChoice) {
      dialog.querySelectorAll("[data-model-choice]").forEach(function (choice) {
        choice.addEventListener("click", function (event) {
          event.preventDefault();
          if (modelInput) {
            modelInput.value = choice.getAttribute("data-model-choice") || "";
          }
          form.setAttribute("data-model-chosen", "true");
          if (dialog.open) {
            dialog.close();
          }
          if (typeof form.requestSubmit === "function") {
            form.requestSubmit(choice);
          } else {
            form.submit();
          }
        });
      });
    }

    form.addEventListener("submit", function (event) {
      if (form.getAttribute("data-submitting") === "true") {
        event.preventDefault();
        return;
      }
      if (
        needsModelChoice &&
        form.getAttribute("data-model-chosen") !== "true" &&
        lemmatize &&
        lemmatize.checked &&
        dialog &&
        typeof dialog.showModal === "function"
      ) {
        event.preventDefault();
        if (!dialog.open) {
          dialog.showModal();
        }
        var firstChoice = dialog.querySelector("[data-model-choice]");
        if (firstChoice) {
          firstChoice.focus();
        }
        return;
      }
      form.setAttribute("data-submitting", "true");
      form.setAttribute("aria-busy", "true");
      var button = form.querySelector("[data-import-submit]");
      if (button) {
        button.disabled = true;
      }
      if (lemmatize && lemmatize.checked) {
        var labelDefault = form.querySelector("[data-import-label-default]");
        var labelBusy = form.querySelector("[data-import-label-busy]");
        if (labelDefault) {
          labelDefault.hidden = true;
        }
        if (labelBusy) {
          labelBusy.hidden = false;
        }
        var status = document.getElementById("import-status");
        if (status) {
          status.hidden = false;
        }
      }
    });
  })();

  // A lemmatize scan can run for minutes: show a busy state and disable
  // the button on submit so it cannot be double-clicked. The server
  // rejects a second concurrent scan as well.
  (function initScanForm() {
    var form = document.querySelector("[data-scan-form]");
    if (!form) {
      return;
    }
    var dialog = document.querySelector("[data-model-dialog]");
    var modelInput = form.querySelector("[data-model-input]");
    var needsModelChoice = form.getAttribute("data-large-model-available") === "true";

    if (dialog && needsModelChoice) {
      dialog.querySelectorAll("[data-model-choice]").forEach(function (choice) {
        choice.addEventListener("click", function (event) {
          event.preventDefault();
          if (modelInput) {
            modelInput.value = choice.getAttribute("data-model-choice") || "";
          }
          form.setAttribute("data-model-chosen", "true");
          if (dialog.open) {
            dialog.close();
          }
          if (typeof form.requestSubmit === "function") {
            form.requestSubmit();
          } else {
            form.submit();
          }
        });
      });
    }

    form.addEventListener("submit", function (event) {
      if (form.getAttribute("data-submitting") === "true") {
        event.preventDefault();
        return;
      }
      if (
        needsModelChoice &&
        form.getAttribute("data-model-chosen") !== "true" &&
        dialog &&
        typeof dialog.showModal === "function"
      ) {
        event.preventDefault();
        if (!dialog.open) {
          dialog.showModal();
        }
        var firstChoice = dialog.querySelector("[data-model-choice]");
        if (firstChoice) {
          firstChoice.focus();
        }
        return;
      }
      form.setAttribute("data-submitting", "true");
      form.setAttribute("aria-busy", "true");
      form.classList.add("is-scanning");
      var button = form.querySelector("[data-scan-button]");
      if (button) {
        button.disabled = true;
      }
      var labelDefault = form.querySelector("[data-scan-label-default]");
      var labelBusy = form.querySelector("[data-scan-label-busy]");
      if (labelDefault) {
        labelDefault.hidden = true;
      }
      if (labelBusy) {
        labelBusy.hidden = false;
      }
      var status = document.getElementById("scan-status");
      if (status) {
        status.hidden = false;
      }
    });
  })();

  // Row menus, the reader display popover and the vocabulary advanced
  // popover: focus the rename field and close on outside click/Esc. The
  // advanced details is re-rendered by HTMX filter swaps, so query live.
  (function initLibraryRowMenus() {
    var popoverSelector = ".row-menu, .reader-display, .advanced-settings";
    var menus = document.querySelectorAll(popoverSelector);

    menus.forEach(function (menu) {
      var rename = menu.querySelector(".menu-rename");
      if (!rename) {
        return;
      }
      rename.addEventListener("toggle", function () {
        if (!rename.open) {
          return;
        }
        var input = rename.querySelector('input[name="title"]');
        if (!input) {
          return;
        }
        input.focus();
        input.select();
      });
    });

    document.addEventListener("click", function (event) {
      document.querySelectorAll(popoverSelector).forEach(function (menu) {
        if (menu.open && !menu.contains(event.target)) {
          menu.open = false;
        }
      });
    });
    registerEscapeLayer(30, function () {
      var closed = false;
      document.querySelectorAll(popoverSelector).forEach(function (menu) {
        if (menu.open) {
          menu.open = false;
          closed = true;
        }
      });
      return closed;
    });
  })();

  // Click the page counter to jump directly to another page.
  (function initPageJump() {
    var container = document.querySelector("[data-page-jump]");
    if (!container) {
      return;
    }
    var trigger = container.querySelector("[data-page-jump-trigger]");
    var form = container.querySelector("[data-page-jump-form]");
    var input = container.querySelector("[data-page-jump-input]");
    var textId = container.getAttribute("data-text-id");
    var pageCount = parseInt(container.getAttribute("data-page-count") || "", 10);
    var currentPage = parseInt(
      container.getAttribute("data-page-number") || "",
      10
    );
    if (!trigger || !form || !input || !textId || !isFinite(pageCount)) {
      return;
    }

    function show() {
      trigger.hidden = true;
      form.hidden = false;
      if (isFinite(currentPage)) {
        input.value = String(currentPage);
      }
      input.focus();
      input.select();
    }

    function hide() {
      form.hidden = true;
      trigger.hidden = false;
    }

    trigger.addEventListener("click", show);
    form.addEventListener("submit", function (event) {
      event.preventDefault();
      var page = Math.round(Number(input.value));
      if (!isFinite(page)) {
        hide();
        trigger.focus();
        return;
      }
      page = Math.min(pageCount, Math.max(1, page));
      if (page === currentPage) {
        hide();
        trigger.focus();
        return;
      }
      window.location.assign(
        "/texts/" +
          encodeURIComponent(textId) +
          "/pages/" +
          page +
          (container.getAttribute("data-peek") === "true" ? "?peek=1" : "")
      );
    });
    input.addEventListener("keydown", function (event) {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        hide();
        trigger.focus();
      }
    });
    document.addEventListener("click", function (event) {
      if (!form.hidden && !container.contains(event.target)) {
        hide();
      }
    });
  })();

  // Reading time: only count time while the reader is actually visible.
  // Reports are small and idempotent from the client's perspective; the
  // server adds them to the current UTC day.
  (function initReadingTimer() {
    var reader = document.querySelector(".reader-text");
    if (!reader || document.querySelector("[data-reader-peek=\"true\"]")) {
      return;
    }
    var endpoint = "/stats/reading-time";
    var HEARTBEAT_MS = 10000;
    var MAX_CHUNK_SECONDS = 300;
    var last = Date.now();
    var visible = document.visibilityState !== "hidden";
    var bottomReached = false;
    var pageMatch = window.location.pathname.match(/^\/texts\/(\d+)\/pages\/(\d+)$/);
    var pageContext = pageMatch ? { textId: pageMatch[1], page: pageMatch[2] } : null;

    function send(seconds) {
      var value = Math.min(MAX_CHUNK_SECONDS, Math.floor(seconds));
      if (value < 1 && !(pageContext && bottomReached)) {
        return;
      }
      var body = new URLSearchParams();
      body.set("seconds", String(value));
      if (pageContext) {
        body.set("text_id", pageContext.textId);
        body.set("page", pageContext.page);
        body.set("bottom", bottomReached ? "1" : "0");
      }
      try {
        if (navigator.sendBeacon && navigator.sendBeacon(endpoint, body)) {
          return;
        }
      } catch (error) {}
      fetch(endpoint, {
        method: "POST",
        body: body,
        keepalive: true
      }).catch(function () {});
    }

    function flush() {
      if (!visible) {
        return;
      }
      var now = Date.now();
      var elapsed = (now - last) / 1000;
      last = now;
      send(elapsed);
    }

    // Seeing the reader footer means the page bottom was reached; the
    // flag rides along with the next heartbeat (and is sticky server-side).
    var footer = document.querySelector(".reader-footer");
    if (footer && "IntersectionObserver" in window) {
      var observer = new IntersectionObserver(function (entries) {
        entries.forEach(function (entry) {
          if (entry.isIntersecting) {
            bottomReached = true;
          }
        });
      });
      observer.observe(footer);
    }

    setInterval(flush, HEARTBEAT_MS);
    document.addEventListener("visibilitychange", function () {
      if (document.visibilityState === "hidden") {
        flush();
        visible = false;
      } else {
        last = Date.now();
        visible = true;
      }
    });
    window.addEventListener("pagehide", flush);
  })();

  // Browser text-to-speech: pronunciation buttons ([data-pronounce], in
  // the term panel and the quick lookup) and the reader's read-aloud
  // toggle ([data-read-aloud]). Uses the browser's built-in German
  // voice; nothing is downloaded or stored. When speechSynthesis is
  // unavailable the buttons hide themselves.
  (function initTextToSpeech() {
    var pronounceButtons = document.querySelectorAll("[data-pronounce]");
    var readButton = document.querySelector("[data-read-aloud]");
    if (!("speechSynthesis" in window) || !("SpeechSynthesisUtterance" in window)) {
      pronounceButtons.forEach(function (button) {
        button.hidden = true;
      });
      if (readButton) {
        readButton.hidden = true;
      }
      return;
    }

    var startLabel = appConfig("msg-tts-read", "Read aloud");
    var stopLabel = appConfig("msg-tts-stop", "Stop");
    var readLabel = readButton
      ? readButton.querySelector("[data-read-aloud-label]")
      : null;
    var readingAloud = false;

    function germanVoice() {
      var voices = window.speechSynthesis.getVoices() || [];
      for (var i = 0; i < voices.length; i++) {
        if (voices[i].lang && voices[i].lang.toLowerCase().indexOf("de") === 0) {
          return voices[i];
        }
      }
      return null;
    }

    function makeUtterance(text, rate) {
      var utterance = new SpeechSynthesisUtterance(text);
      utterance.lang = "de-DE";
      var voice = germanVoice();
      if (voice) {
        utterance.voice = voice;
      }
      utterance.rate = rate;
      return utterance;
    }

    function setReadingAloud(on) {
      readingAloud = on;
      if (readButton) {
        readButton.setAttribute("aria-pressed", on ? "true" : "false");
        readButton.classList.toggle("is-speaking", on);
      }
      if (readLabel) {
        readLabel.textContent = on ? stopLabel : startLabel;
      }
    }

    function stopSpeech() {
      window.speechSynthesis.cancel();
      setReadingAloud(false);
    }

    // Delegated click: the panel and quick lookup are swapped in by HTMX,
    // so their pronunciation buttons cannot be bound directly.
    document.addEventListener("click", function (event) {
      var target = event.target;
      var button =
        target && target.closest ? target.closest("[data-pronounce]") : null;
      if (!button) {
        return;
      }
      event.preventDefault();
      stopSpeech();
      var text = button.getAttribute("data-pronounce") || "";
      if (text) {
        window.speechSynthesis.speak(makeUtterance(text, 0.9));
      }
    });

    if (readButton) {
      readButton.addEventListener("click", function () {
        if (readingAloud || window.speechSynthesis.speaking) {
          stopSpeech();
          return;
        }
        var reader = document.querySelector(".reader-text");
        var text = reader
          ? (reader.innerText || reader.textContent || "")
              .replace(/\s+/g, " ")
              .trim()
          : "";
        if (!text) {
          return;
        }
        // Queue one utterance per sentence: browsers tend to stall or
        // truncate a single very long utterance.
        var sentences =
          text.match(/[^.!?…]+[.!?…]+["»”)]?\s*|[^.!?…]+$/g) || [text];
        var utterances = sentences
          .map(function (sentence) {
            return sentence.trim();
          })
          .filter(function (sentence) {
            return sentence.length > 0;
          });
        if (!utterances.length) {
          return;
        }
        setReadingAloud(true);
        utterances.forEach(function (sentence, index) {
          var utterance = makeUtterance(sentence, 1);
          if (index === utterances.length - 1) {
            utterance.onend = function () {
              setReadingAloud(false);
            };
            utterance.onerror = function () {
              setReadingAloud(false);
            };
          }
          window.speechSynthesis.speak(utterance);
        });
      });
    }

    window.addEventListener("pagehide", function () {
      window.speechSynthesis.cancel();
    });
  })();

  // External dictionary lookups: every Look up link opens in a new tab and
  // shares a short click cooldown so dict.cc rate limits are not triggered by
  // rapid successive lookups. The timestamp lives in localStorage to cover
  // reloads and other tabs.
  (function initDictionaryLookupCooldown() {
    var COOLDOWN_MS = 4000;
    var STORAGE_KEY = "wordbytes.dictionary.lastLookup";
    var timer = null;
    var memoryLast = 0;

    function readLastLookup() {
      var stored = 0;
      try {
        stored = parseInt(localStorage.getItem(STORAGE_KEY) || "0", 10) || 0;
      } catch (error) {}
      if (stored > memoryLast) {
        memoryLast = stored;
      }
      return memoryLast;
    }

    function recordLookup(now) {
      memoryLast = now;
      try {
        localStorage.setItem(STORAGE_KEY, String(now));
      } catch (error) {}
    }

    function remainingMs() {
      return Math.max(0, COOLDOWN_MS - (Date.now() - readLastLookup()));
    }

    function syncLinks() {
      var remaining = remainingMs();
      var links = document.querySelectorAll("[data-dict-lookup]");
      if (remaining <= 0) {
        if (timer) {
          window.clearInterval(timer);
          timer = null;
        }
        links.forEach(function (link) {
          link.classList.remove("is-cooling");
          link.removeAttribute("aria-disabled");
          if (link.hasAttribute("data-dict-title")) {
            var original = link.getAttribute("data-dict-title") || "";
            if (link.getAttribute("title") !== original) {
              link.setAttribute("title", original);
            }
          }
        });
        return;
      }
      var seconds = Math.ceil(remaining / 1000);
      var message = appConfig(
        "msg-dict-cooldown",
        "Please wait {seconds}s before the next dictionary lookup."
      ).replace("{seconds}", String(seconds));
      links.forEach(function (link) {
        if (!link.hasAttribute("data-dict-title")) {
          link.setAttribute("data-dict-title", link.getAttribute("title") || "");
        }
        link.classList.add("is-cooling");
        link.setAttribute("aria-disabled", "true");
        if (link.getAttribute("title") !== message) {
          link.setAttribute("title", message);
        }
      });
      if (!timer) {
        timer = window.setInterval(syncLinks, 250);
      }
    }

    function blockDuringCooldown(event) {
      var target = event.target;
      var link = target && target.closest ? target.closest("a[data-dict-lookup]") : null;
      if (!link) {
        return;
      }
      if (remainingMs() > 0) {
        event.preventDefault();
        event.stopPropagation();
        syncLinks();
        return;
      }
      recordLookup(Date.now());
      syncLinks();
    }

    document.addEventListener("click", blockDuringCooldown);
    document.addEventListener("auxclick", function (event) {
      if (event.button === 1) {
        blockDuringCooldown(event);
      }
    });
    document.body.addEventListener("htmx:afterSwap", syncLinks);
    window.addEventListener("storage", function (event) {
      if (event.key === STORAGE_KEY) {
        syncLinks();
      }
    });
    syncLinks();
  })();

  // Statistics charts and heatmap: one floating tooltip shared by every
  // element carrying data-chart-tooltip. Pointer events position it near the
  // cursor; keyboard focus falls back to the element's bounds.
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
