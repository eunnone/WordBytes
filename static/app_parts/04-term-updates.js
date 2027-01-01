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

  // Keyboard next/previous: continuous mode scrolls the stream (loading a
  // neighboring page when needed); paged mode keeps clicking the links.
  function navigateReaderStep(direction) {
    if (readerScroll && readerScroll.isActive()) {
      if (direction > 0) {
        readerScroll.nextPage();
      } else {
        readerScroll.previousPage();
      }
      return true;
    }
    clickIfPresent(direction > 0 ? "#next-page" : "#prev-page");
    return false;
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

