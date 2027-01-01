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

