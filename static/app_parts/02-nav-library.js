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
