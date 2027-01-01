  (function initReaderContinuous() {
    var root = document.documentElement;
    if (root.getAttribute("data-reader-mode") !== "scroll") {
      return;
    }
    var stream = document.querySelector("[data-reader-stream]");
    if (
      !stream ||
      stream.getAttribute("data-continuous-available") !== "true" ||
      !("fetch" in window) ||
      !("DOMParser" in window) ||
      !window.history ||
      typeof window.history.replaceState !== "function"
    ) {
      return;
    }
    var textId = stream.getAttribute("data-text-id") || "";
    var pageCount = parseInt(stream.getAttribute("data-page-count") || "", 10);
    var initialPage = parseInt(stream.getAttribute("data-start-page") || "", 10);
    if (!textId || !isFinite(pageCount) || pageCount < 2 || !isFinite(initialPage)) {
      return;
    }
    var initialSection = stream.querySelector(
      '[data-reader-page][data-page-number="' + initialPage + '"]'
    );
    if (!initialSection) {
      return;
    }

    var WINDOW_BEHIND = 3;
    var WINDOW_AHEAD = 2;
    var PREFETCH_PX = 1100;
    var statusEl = stream.querySelector("[data-reader-load-status]");
    var messageEl = stream.querySelector("[data-reader-load-message]");
    var retryButton = statusEl ? statusEl.querySelector("[data-reader-retry]") : null;
    var labels = {
      loadingNext:
        stream.getAttribute("data-msg-loading-next") || "Loading next page…",
      errorNext:
        stream.getAttribute("data-msg-error-next") ||
        "Couldn't load the next page.",
      loadingPage:
        stream.getAttribute("data-msg-loading-page") || "Loading page…",
      errorPage:
        stream.getAttribute("data-msg-error-page") || "Couldn't load this page.",
      page: stream.getAttribute("data-label-page") || "Page",
      retry: stream.getAttribute("data-label-retry") || "Retry"
    };
    var sections = {};
    sections[initialPage] = initialSection;
    var minPage = initialPage;
    var maxPage = initialPage;
    var currentActive = initialPage;
    var loadingNext = false;
    var nextLoadFailed = false;
    var rehydrating = {};
    var rehydratePromises = {};
    var frameQueued = false;
    var activationInFlight = false;
    var pendingActivation = null;
    var pendingNextScroll = null;

    function pageUrl(pageNumber) {
      return "/texts/" + encodeURIComponent(textId) + "/pages/" + pageNumber;
    }

    function fragmentUrl(pageNumber, heading) {
      return pageUrl(pageNumber) + "/fragment" + (heading ? "?heading=1" : "");
    }

    function processHtmx(node) {
      if (window.htmx && typeof window.htmx.process === "function") {
        try {
          window.htmx.process(node);
        } catch (error) {}
      }
    }

    function notifyPagesChanged() {
      document.dispatchEvent(new CustomEvent("reader:pageschanged"));
    }

    function notifyPageChange(previous, page) {
      document.dispatchEvent(
        new CustomEvent("reader:pagechange", {
          detail: { page: page, previous: previous }
        })
      );
    }

    function stripNonFinalFooters() {
      Object.keys(sections).forEach(function (key) {
        var pageNumber = parseInt(key, 10);
        var section = sections[key];
        if (!section || pageNumber >= pageCount) {
          return;
        }
        if (section.getAttribute("data-last-page") !== "true") {
          var footer = section.querySelector(".reader-footer");
          if (footer) {
            footer.remove();
          }
        }
      });
    }

    function setNextStatus(mode) {
      if (!statusEl) {
        return;
      }
      if (mode === "idle") {
        statusEl.hidden = true;
        if (messageEl) {
          messageEl.textContent = "";
        }
        if (retryButton) {
          retryButton.hidden = true;
        }
        return;
      }
      statusEl.hidden = false;
      if (mode === "loading") {
        if (messageEl) {
          messageEl.textContent = labels.loadingNext;
        }
        if (retryButton) {
          retryButton.hidden = true;
        }
      } else {
        if (messageEl) {
          messageEl.textContent = labels.errorNext;
        }
        if (retryButton) {
          retryButton.hidden = false;
        }
      }
    }

    function parseFragment(html) {
      var doc = new DOMParser().parseFromString(html, "text/html");
      var node = doc.querySelector("[data-reader-page]");
      if (!node) {
        return null;
      }
      return document.importNode(node, true);
    }

    function fetchFragment(pageNumber, heading) {
      return fetch(fragmentUrl(pageNumber, heading), {
        credentials: "same-origin",
        headers: { "X-Requested-With": "reader-continuous" }
      })
        .then(function (response) {
          if (!response.ok) {
            throw new Error("fragment " + response.status);
          }
          return response.text();
        })
        .then(function (html) {
          var node = parseFragment(html);
          if (!node) {
            throw new Error("missing reader fragment");
          }
          return node;
        });
    }

    function queueActivation(pageNumber) {
      pendingActivation = pageNumber;
      if (activationInFlight) {
        return;
      }
      sendNextActivation();
    }

    function sendNextActivation() {
      if (pendingActivation === null) {
        activationInFlight = false;
        return;
      }
      var pageNumber = pendingActivation;
      pendingActivation = null;
      activationInFlight = true;
      fetch(pageUrl(pageNumber) + "/visit", {
        method: "POST",
        credentials: "same-origin",
        keepalive: true,
        headers: { "X-Requested-With": "reader-continuous" }
      })
        .catch(function () {})
        .then(function () {
          sendNextActivation();
        });
    }

    function updateUrl(pageNumber) {
      var url = pageUrl(pageNumber);
      if (window.location.pathname !== url) {
        window.history.replaceState(window.history.state, "", url);
      }
    }

    function updatePageJump(pageNumber) {
      var jump = document.querySelector("[data-page-jump]");
      if (!jump) {
        return;
      }
      jump.setAttribute("data-page-number", String(pageNumber));
      var trigger = jump.querySelector("[data-page-jump-trigger]");
      if (trigger) {
        trigger.textContent = pageNumber + " / " + pageCount;
      }
      var input = jump.querySelector("[data-page-jump-input]");
      var form = jump.querySelector("[data-page-jump-form]");
      if (input && form && form.hidden) {
        input.value = String(pageNumber);
      }
    }

    function updateChapterLinks(pageNumber) {
      var links = document.querySelectorAll(".chapter-menu-link[data-chapter-start]");
      if (!links.length) {
        return;
      }
      var activeLink = null;
      links.forEach(function (link) {
        var start = parseInt(link.getAttribute("data-chapter-start") || "", 10);
        if (isFinite(start) && start <= pageNumber) {
          activeLink = link;
        }
      });
      links.forEach(function (link) {
        var current = link === activeLink;
        link.classList.toggle("is-current", current);
        if (current) {
          link.setAttribute("aria-current", "page");
        } else {
          link.removeAttribute("aria-current");
        }
      });
    }

    function headerOffset() {
      var value = parseFloat(
        window.getComputedStyle(root).getPropertyValue("--header-offset")
      );
      return (isFinite(value) ? value : 0) + 12;
    }

    function scrollToSection(section, behavior) {
      if (!section) {
        return;
      }
      var top = Math.max(
        0,
        section.getBoundingClientRect().top + window.scrollY - headerOffset()
      );
      window.scrollTo({ top: top, behavior: behavior || "smooth" });
    }

    function renderPlaceholder(section, pageNumber, state) {
      section.innerHTML = "";
      var wrap = document.createElement("div");
      wrap.className = "reader-page-placeholder";
      var label = document.createElement("span");
      label.textContent = labels.page + " " + pageNumber;
      wrap.appendChild(label);
      if (state === "loading") {
        var loading = document.createElement("span");
        loading.textContent = labels.loadingPage;
        wrap.appendChild(loading);
      } else if (state === "error") {
        var errorText = document.createElement("span");
        errorText.textContent = labels.errorPage;
        wrap.appendChild(errorText);
        var retry = document.createElement("button");
        retry.type = "button";
        retry.className = "button small";
        retry.setAttribute("data-reader-placeholder-retry", String(pageNumber));
        retry.textContent = labels.retry;
        wrap.appendChild(retry);
      }
      section.appendChild(wrap);
      section.setAttribute("data-loaded", "false");
      section.setAttribute("data-unloaded", state);
    }

    function unloadPage(pageNumber, section) {
      if (!section || section.getAttribute("data-loaded") !== "true") {
        return;
      }
      var height = section.getBoundingClientRect().height;
      if (!isFinite(height) || height < 1) {
        return;
      }
      section.style.minHeight = Math.round(height) + "px";
      renderPlaceholder(section, pageNumber, "idle");
    }

    function maybeUnload() {
      Object.keys(sections).forEach(function (key) {
        var pageNumber = parseInt(key, 10);
        var section = sections[key];
        if (!section || pageNumber === currentActive || rehydrating[pageNumber]) {
          return;
        }
        if (
          pageNumber < currentActive - WINDOW_BEHIND ||
          pageNumber > currentActive + WINDOW_AHEAD
        ) {
          unloadPage(pageNumber, section);
        }
      });
    }

    function maybeRehydrate() {
      var viewport = window.innerHeight || 0;
      Object.keys(sections).forEach(function (key) {
        var pageNumber = parseInt(key, 10);
        var section = sections[key];
        if (
          !section ||
          section.getAttribute("data-loaded") === "true" ||
          section.getAttribute("data-unloaded") === "error" ||
          rehydrating[pageNumber]
        ) {
          return;
        }
        var rect = section.getBoundingClientRect();
        if (rect.bottom > -viewport && rect.top < viewport * 2) {
          rehydratePage(pageNumber, false);
        }
      });
    }

    function rehydratePage(pageNumber, force) {
      var current = sections[pageNumber];
      if (!current || current.getAttribute("data-loaded") === "true") {
        return Promise.resolve();
      }
      if (rehydrating[pageNumber]) {
        return rehydratePromises[pageNumber] || Promise.resolve();
      }
      if (!force && current.getAttribute("data-unloaded") === "error") {
        return Promise.resolve();
      }
      var heading = current.getAttribute("data-chapter-heading") === "true";
      rehydrating[pageNumber] = true;
      renderPlaceholder(current, pageNumber, "loading");
      var promise = fetchFragment(pageNumber, heading)
        .then(function (node) {
          delete rehydrating[pageNumber];
          delete rehydratePromises[pageNumber];
          var existing = sections[pageNumber];
          if (!existing || !existing.parentNode) {
            return;
          }
          var oldRect = existing.getBoundingClientRect();
          existing.parentNode.replaceChild(node, existing);
          sections[pageNumber] = node;
          processHtmx(node);
          var newRect = node.getBoundingClientRect();
          if (oldRect.bottom <= 0 && Math.abs(newRect.height - oldRect.height) > 0.5) {
            window.scrollBy(0, newRect.height - oldRect.height);
          }
          notifyPagesChanged();
          scheduleTick();
        })
        .catch(function () {
          delete rehydrating[pageNumber];
          delete rehydratePromises[pageNumber];
          var existing = sections[pageNumber];
          if (!existing || !existing.parentNode) {
            return;
          }
          renderPlaceholder(existing, pageNumber, "error");
        });
      rehydratePromises[pageNumber] = promise;
      return promise;
    }

    function loadNext(force) {
      if (loadingNext || maxPage >= pageCount) {
        return Promise.resolve();
      }
      if (nextLoadFailed && !force) {
        return Promise.resolve();
      }
      var next = maxPage + 1;
      loadingNext = true;
      nextLoadFailed = false;
      setNextStatus("loading");
      return fetchFragment(next, false)
        .then(function (node) {
          loadingNext = false;
          if (sections[next]) {
            setNextStatus("idle");
            return;
          }
          if (statusEl) {
            stream.insertBefore(node, statusEl);
          } else {
            stream.appendChild(node);
          }
          sections[next] = node;
          maxPage = next;
          stripNonFinalFooters();
          processHtmx(node);
          setNextStatus("idle");
          notifyPagesChanged();
          if (pendingNextScroll === next) {
            pendingNextScroll = null;
            scrollToSection(node, "smooth");
          }
          scheduleTick();
        })
        .catch(function () {
          loadingNext = false;
          nextLoadFailed = true;
          if (pendingNextScroll === next) {
            pendingNextScroll = null;
          }
          setNextStatus("error");
        });
    }

    function maybeLoadNext() {
      if (loadingNext || nextLoadFailed || maxPage >= pageCount) {
        return;
      }
      var last = sections[maxPage];
      if (!last || last.getAttribute("data-loaded") !== "true") {
        return;
      }
      var rect = last.getBoundingClientRect();
      var viewport = window.innerHeight || 0;
      if (rect.bottom <= viewport + PREFETCH_PX) {
        loadNext(false);
      }
    }

    function updateActivePage() {
      var loaded = stream.querySelectorAll(
        '[data-reader-page][data-loaded="true"]'
      );
      if (!loaded.length) {
        return;
      }
      var line = (window.innerHeight || 0) * 0.5;
      var chosen = loaded[0];
      var atBottom =
        window.scrollY + window.innerHeight >=
        document.documentElement.scrollHeight - 2;
      if (atBottom) {
        chosen = loaded[loaded.length - 1];
      } else {
        for (var i = 0; i < loaded.length; i++) {
          if (loaded[i].getBoundingClientRect().top <= line) {
            chosen = loaded[i];
          } else {
            break;
          }
        }
      }
      var pageNumber = parseInt(chosen.getAttribute("data-page-number") || "", 10);
      if (!isFinite(pageNumber) || pageNumber === currentActive) {
        return;
      }
      var previous = currentActive;
      currentActive = pageNumber;
      updateUrl(pageNumber);
      updatePageJump(pageNumber);
      updateChapterLinks(pageNumber);
      notifyPageChange(previous, pageNumber);
      queueActivation(pageNumber);
    }

    function tick() {
      frameQueued = false;
      updateActivePage();
      maybeRehydrate();
      maybeUnload();
      maybeLoadNext();
    }

    function scheduleTick() {
      if (frameQueued) {
        return;
      }
      frameQueued = true;
      window.requestAnimationFrame(tick);
    }

    function goToPage(pageNumber) {
      if (!isFinite(pageNumber) || pageNumber < 1 || pageNumber > pageCount) {
        return false;
      }
      var section = sections[pageNumber];
      if (!section) {
        return false;
      }
      if (section.getAttribute("data-loaded") === "true") {
        scrollToSection(section, "smooth");
        return true;
      }
      scrollToSection(section, "smooth");
      rehydratePage(
        pageNumber,
        section.getAttribute("data-unloaded") === "error"
      ).then(function () {
        var restored = sections[pageNumber];
        if (restored && restored.getAttribute("data-loaded") === "true") {
          scrollToSection(restored, "smooth");
        }
      });
      return true;
    }

    function nextPage() {
      var target = currentActive + 1;
      if (target > pageCount) {
        return;
      }
      if (sections[target]) {
        goToPage(target);
        return;
      }
      if (target === maxPage + 1) {
        nextLoadFailed = false;
        pendingNextScroll = target;
        if (!loadingNext) {
          loadNext(true);
        }
        return;
      }
      window.location.assign(pageUrl(target));
    }

    function previousPage() {
      var target = currentActive - 1;
      if (target < 1) {
        return;
      }
      if (sections[target]) {
        goToPage(target);
        return;
      }
      window.location.assign(pageUrl(target));
    }

    function activePageText() {
      var section = sections[currentActive];
      if (
        !section ||
        section.getAttribute("data-loaded") !== "true"
      ) {
        return "";
      }
      var reader = section.querySelector(".reader-text");
      return reader ? reader.innerText || reader.textContent || "" : "";
    }

    function watchInlineReadForms() {
      document.addEventListener("submit", function (event) {
        var form = event.target;
        if (
          !form ||
          !form.matches ||
          !form.matches("[data-reader-inline-read]") ||
          !readerScroll ||
          !readerScroll.isActive()
        ) {
          return;
        }
        event.preventDefault();
        if (
          form.getAttribute("data-read-busy") === "true" ||
          form.getAttribute("data-read-done") === "true"
        ) {
          return;
        }
        var button = form.querySelector('button[type="submit"]');
        form.setAttribute("data-read-busy", "true");
        if (button) {
          button.disabled = true;
        }
        fetch(form.action, {
          method: "POST",
          credentials: "same-origin",
          headers: {
            Accept: "application/json",
            "Content-Type": "application/x-www-form-urlencoded;charset=UTF-8"
          },
          body: new URLSearchParams(new FormData(form))
        })
          .then(function (response) {
            if (!response.ok) {
              throw new Error("page read " + response.status);
            }
            return response.json();
          })
          .then(function (data) {
            form.setAttribute("data-read-busy", "false");
            form.setAttribute("data-read-done", "true");
            form.querySelectorAll("input, button").forEach(function (field) {
              field.disabled = true;
            });
            if (button) {
              button.textContent =
                (form.getAttribute("data-read-label") || "Read") + " ✓";
            }
            if (data && data.updates) {
              data.updates.forEach(function (update) {
                document.body.dispatchEvent(
                  new CustomEvent("termUpdated", { detail: update })
                );
              });
            }
          })
          .catch(function () {
            form.setAttribute("data-read-busy", "false");
            if (button) {
              button.disabled = false;
            }
            HTMLFormElement.prototype.submit.call(form);
          });
      });
    }

    stream.addEventListener("click", function (event) {
      var target = event.target;
      var retry =
        target && target.closest
          ? target.closest("[data-reader-placeholder-retry]")
          : null;
      if (retry) {
        var page = parseInt(
          retry.getAttribute("data-reader-placeholder-retry") || "",
          10
        );
        if (isFinite(page)) {
          rehydratePage(page, true);
        }
      }
    });

    if (retryButton) {
      retryButton.addEventListener("click", function () {
        if (loadingNext) {
          return;
        }
        nextLoadFailed = false;
        loadNext(true);
      });
    }

    document.addEventListener("click", function (event) {
      var target = event.target;
      var link =
        target && target.closest
          ? target.closest(".chapter-menu-link[data-chapter-start]")
          : null;
      if (!link) {
        return;
      }
      var page = parseInt(link.getAttribute("data-chapter-start") || "", 10);
      if (!isFinite(page) || !sections[page]) {
        return;
      }
      if (goToPage(page)) {
        event.preventDefault();
        if (window.matchMedia && window.matchMedia("(max-width: 900px)").matches) {
          var close = document.querySelector("[data-chapters-close]");
          if (close) {
            close.click();
          }
        }
      }
    });

    root.setAttribute("data-reader-continuous", "on");
    stripNonFinalFooters();
    watchInlineReadForms();
    updateUrl(initialPage);
    updatePageJump(initialPage);
    updateChapterLinks(initialPage);

    readerScroll = {
      isActive: function () {
        return root.getAttribute("data-reader-continuous") === "on";
      },
      currentPage: function () {
        return currentActive;
      },
      goToPage: goToPage,
      nextPage: nextPage,
      previousPage: previousPage,
      activePageText: activePageText
    };

    window.addEventListener("scroll", scheduleTick, { passive: true });
    window.addEventListener("resize", scheduleTick);
    document.addEventListener("reader:pageschanged", scheduleTick);
    document.body.addEventListener("htmx:afterSwap", scheduleTick);
    if ("ResizeObserver" in window) {
      new ResizeObserver(scheduleTick).observe(stream);
    }
    notifyPagesChanged();
    scheduleTick();
  })();

  function readerSpeechText() {
    if (readerScroll && readerScroll.isActive()) {
      return readerScroll.activePageText();
    }
    var reader = document.querySelector(".reader-text");
    return reader ? reader.innerText || reader.textContent || "" : "";
  }

  // Click the page counter to jump directly to another page.
