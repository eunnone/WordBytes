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

  // Continuous reading mode: prefetch and append the next page as the reader
  // approaches the end, keep a small window of live pages around the active
  // one, and only report progress for the page that is actually being read.
