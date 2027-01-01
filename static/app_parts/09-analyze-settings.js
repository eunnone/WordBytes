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
