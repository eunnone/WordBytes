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

  // Compact panel: the heading word toggles an inline rename field, the
  // heading check submits, and existing words auto-save changed fields.
  document.body.addEventListener("click", function (event) {
    var target = event.target;
    if (!target || !target.closest) {
      return;
    }
    var editToggle = target.closest("[data-term-edit-toggle]");
    if (editToggle) {
      var scope = editToggle.closest("#term-panel") || document;
      var wordEdit = scope.querySelector("[data-term-word-edit]");
      if (!wordEdit) {
        return;
      }
      wordEdit.hidden = !wordEdit.hidden;
      editToggle.setAttribute("aria-expanded", wordEdit.hidden ? "false" : "true");
      if (!wordEdit.hidden) {
        var input = wordEdit.querySelector('input[name="text"]');
        if (input) {
          input.focus();
          input.select();
        }
      }
      return;
    }
    var saveButton = target.closest("[data-term-save]");
    if (saveButton) {
      event.preventDefault();
      try {
        sessionStorage.setItem("wordbytes.termSaved", "1");
      } catch (error) {}
      var saveScope = saveButton.closest("#term-panel") || document;
      submitTermPanel(saveScope.querySelector("#term-form"));
    }
  });

  document.body.addEventListener("change", function (event) {
    var target = event.target;
    if (!target || !target.form) {
      return;
    }
    var form = target.form;
    if (form.id !== "term-form" || !form.hasAttribute("data-status-remote")) {
      return;
    }
    if (target.name === "status") {
      return; // status uses its own HTMX request above
    }
    try {
      sessionStorage.setItem("wordbytes.termSaved", "1");
    } catch (error) {}
    submitTermPanel(form);
  });

  // Shows a brief "Saved" note in the freshly swapped panel after an
  // auto-save or heading save-button request.
  function showTermSavedStatus() {
    var saved;
    try {
      saved = sessionStorage.getItem("wordbytes.termSaved") === "1";
      sessionStorage.removeItem("wordbytes.termSaved");
    } catch (error) {
      saved = false;
    }
    if (!saved) {
      return;
    }
    var status = document.querySelector("#term-panel [data-term-save-status]");
    if (!status) {
      return;
    }
    status.textContent = status.getAttribute("data-saved-label") || "Saved";
    status.hidden = false;
    window.clearTimeout(status._hideTimer);
    status._hideTimer = window.setTimeout(function () {
      status.hidden = true;
    }, 2200);
  }

  document.body.addEventListener("htmx:afterSwap", function (event) {
    var target = event.target;
    if (target && (target.id === "term-panel" || (target.closest && target.closest("#term-panel")))) {
      showTermSavedStatus();
    }
  });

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
      if (navigateReaderStep(1)) {
        event.preventDefault();
      }
      return;
    }
    if (event.key === "p" || event.key === "ArrowLeft") {
      if (navigateReaderStep(-1)) {
        event.preventDefault();
      }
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
