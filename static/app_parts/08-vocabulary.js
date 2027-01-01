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
