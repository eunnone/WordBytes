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

    var sentencesButton = card.querySelector("[data-review-sentences-button]");
    var sentencesBox = card.querySelector("#review-sentences");
    if (sentencesButton && sentencesBox) {
      sentencesButton.addEventListener("click", function (event) {
        event.preventDefault();
        var expanded = sentencesButton.getAttribute("aria-expanded") === "true";
        if (expanded) {
          sentencesBox.innerHTML = "";
          sentencesButton.setAttribute("aria-expanded", "false");
          sentencesButton.textContent = sentencesButton.getAttribute("data-show-label");
          return;
        }
        var termId = sentencesButton.getAttribute("data-term-id");
        fetch("/lab/review/sentences?term_id=" + encodeURIComponent(termId), {
          headers: { Accept: "text/html" },
        })
          .then(function (response) {
            if (!response.ok) {
              throw new Error("sentences failed");
            }
            return response.text();
          })
          .then(function (html) {
            sentencesBox.innerHTML = html;
            sentencesButton.setAttribute("aria-expanded", "true");
            sentencesButton.textContent = sentencesButton.getAttribute("data-hide-label");
          })
          .catch(function () {});
      });
    }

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
