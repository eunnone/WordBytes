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

    function currentPageNumber() {
      var dynamic = parseInt(container.getAttribute("data-page-number") || "", 10);
      return isFinite(dynamic) ? dynamic : currentPage;
    }

    function show() {
      trigger.hidden = true;
      form.hidden = false;
      var active = currentPageNumber();
      if (isFinite(active)) {
        currentPage = active;
        input.value = String(active);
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
      var active = currentPageNumber();
      if (page === active) {
        hide();
        trigger.focus();
        return;
      }
      if (readerScroll && readerScroll.isActive() && readerScroll.goToPage(page)) {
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

    // Continuous mode tracks the active page section instead of the original
    // URL/footer, so prefetched pages never receive reading time or completion.
    if (readerScroll && readerScroll.isActive()) {
      var stream = document.querySelector("[data-reader-stream]");
      var textId = stream ? stream.getAttribute("data-text-id") : "";
      if (!stream || !textId) {
        return;
      }
      var activePage = readerScroll.currentPage();
      var bottomSeen = {};
      var pageEndObserver = null;

      function sendPageTime(seconds) {
        var page = activePage;
        var bottom = !!bottomSeen[String(page)];
        var value = Math.min(MAX_CHUNK_SECONDS, Math.floor(seconds));
        if (value < 1 && !bottom) {
          return;
        }
        var body = new URLSearchParams();
        body.set("seconds", String(value));
        body.set("text_id", textId);
        body.set("page", String(page));
        body.set("bottom", bottom ? "1" : "0");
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

      function flushPageTime() {
        if (!visible) {
          return;
        }
        var now = Date.now();
        var elapsed = (now - last) / 1000;
        last = now;
        sendPageTime(elapsed);
      }

      function watchPageEnds() {
        if (!("IntersectionObserver" in window)) {
          return;
        }
        if (!pageEndObserver) {
          pageEndObserver = new IntersectionObserver(function (entries) {
            entries.forEach(function (entry) {
              if (!entry.isIntersecting) {
                return;
              }
              var section =
                entry.target && entry.target.closest
                  ? entry.target.closest("[data-reader-page]")
                  : null;
              if (section) {
                bottomSeen[section.getAttribute("data-page-number") || ""] = true;
              }
            });
          });
        }
        stream
          .querySelectorAll('[data-reader-page][data-loaded="true"]')
          .forEach(function (section) {
            if (section.getAttribute("data-reader-bottom-watched") === "true") {
              return;
            }
            var end = section.querySelector("[data-reader-page-end]");
            if (!end || section.getAttribute("data-last-page") === "true") {
              end = section.querySelector(".reader-footer") || end;
            }
            if (!end) {
              return;
            }
            pageEndObserver.observe(end);
            section.setAttribute("data-reader-bottom-watched", "true");
          });
      }

      document.addEventListener("reader:pageschanged", watchPageEnds);
      document.addEventListener("reader:pagechange", function (event) {
        var next = event.detail && event.detail.page;
        if (!isFinite(next)) {
          return;
        }
        flushPageTime();
        activePage = next;
        last = Date.now();
      });
      watchPageEnds();
      setInterval(flushPageTime, HEARTBEAT_MS);
      document.addEventListener("visibilitychange", function () {
        if (document.visibilityState === "hidden") {
          flushPageTime();
          visible = false;
        } else {
          last = Date.now();
          visible = true;
        }
      });
      window.addEventListener("pagehide", flushPageTime);
      return;
    }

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
        var text = readerSpeechText().replace(/\s+/g, " ").trim();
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
