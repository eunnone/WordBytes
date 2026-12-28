(function () {
  "use strict";

  var configEl = document.getElementById("player-config");
  var mediaInput = document.querySelector("[data-player-media-input]");
  var primaryInput = document.querySelector("[data-player-subtitle-input]");
  var translationInput = document.querySelector("[data-player-translation-input]");
  var stage = document.querySelector("[data-player-stage]");
  var media = document.querySelector("[data-player-media]");
  var primaryOverlay = document.querySelector("[data-player-subtitles]");
  var translationOverlay = document.querySelector(
    "[data-player-subtitles-translation]"
  );
  var emptyState = document.querySelector("[data-player-empty]");
  var statusEl = document.getElementById("player-status");
  var errorEl = document.getElementById("player-error");
  var titleEl = document.querySelector("[data-player-title]");
  var subtitleInfoEl = document.querySelector("[data-player-subtitle-info]");
  var fullscreenButton = document.querySelector("[data-player-fullscreen]");
  var primaryToggle = document.querySelector("[data-player-toggle-primary]");
  var translationToggle = document.querySelector(
    "[data-player-toggle-translation]"
  );
  var transcriptToggle = document.querySelector(
    "[data-player-toggle-transcript]"
  );
  var focusButton = document.querySelector("[data-player-toggle-focus]");
  var focusExitButton = document.querySelector("[data-player-focus-exit]");
  var transcriptPanel = document.querySelector("[data-player-transcript]");
  var transcriptList = document.querySelector("[data-player-transcript-list]");
  var transcriptEmpty = document.querySelector(
    "[data-player-transcript-empty]"
  );
  var playerLayout = document.querySelector(".player-layout");
  var breakdownSection = document.querySelector("[data-player-breakdown]");
  var breakdownTotalEl = document.querySelector(
    "[data-player-breakdown-total]"
  );
  var breakdownCounts = {
    known: document.querySelector("[data-player-breakdown-known]"),
    learning: document.querySelector("[data-player-breakdown-learning]"),
    unknown: document.querySelector("[data-player-breakdown-unknown]"),
    ignored: document.querySelector("[data-player-breakdown-ignored]")
  };
  var breakdownSegs = {
    known: document.querySelector('[data-player-breakdown-seg="known"]'),
    learning: document.querySelector(
      '[data-player-breakdown-seg="learning"]'
    ),
    unknown: document.querySelector('[data-player-breakdown-seg="unknown"]'),
    ignored: document.querySelector(
      '[data-player-breakdown-seg="ignored"]'
    )
  };
  var mkvPanel = document.querySelector("[data-player-mkv-panel]");
  var mkvPrimarySelect = document.querySelector("[data-player-mkv-primary]");
  var mkvTranslationSelect = document.querySelector(
    "[data-player-mkv-translation]"
  );
  var mkvApplyButton = document.querySelector("[data-player-mkv-apply]");
  var mkvStatusEl = document.querySelector("[data-player-mkv-status]");
  var termPanel = document.getElementById("term-panel");

  if (!mediaInput || !media || !stage || !primaryOverlay) {
    return;
  }

  function config(key, fallback) {
    var value = configEl ? configEl.getAttribute("data-" + key) : null;
    return value || fallback || "";
  }

  function setStatus(text) {
    if (statusEl) {
      statusEl.textContent = text || "";
    }
  }

  function showError(text) {
    if (!errorEl) {
      return;
    }
    if (text) {
      errorEl.textContent = text;
      errorEl.hidden = false;
    } else {
      errorEl.textContent = "";
      errorEl.hidden = true;
    }
  }

  function setPressed(button, pressed) {
    if (button) {
      button.setAttribute("aria-pressed", pressed ? "true" : "false");
    }
  }

  function currentMs() {
    var current = Number(media.currentTime);
    if (!isFinite(current) || current < 0) {
      current = 0;
    }
    return Math.round(current * 1000);
  }

  function formatTime(ms) {
    var totalSeconds = Math.max(0, Math.floor(Number(ms) / 1000));
    var hours = Math.floor(totalSeconds / 3600);
    var minutes = Math.floor((totalSeconds % 3600) / 60);
    var seconds = totalSeconds % 60;
    function pad(value) {
      return value < 10 ? "0" + value : String(value);
    }
    if (hours > 0) {
      return hours + ":" + pad(minutes) + ":" + pad(seconds);
    }
    return pad(minutes) + ":" + pad(seconds);
  }

  var mediaObjectUrl = null;
  var rafId = 0;
  var transcriptRows = [];
  var transcriptUserOpen = false;
  var transcriptOpen = false;
  var focusMode = false;
  var lastTranscriptActiveKey = "";
  var focusPanelCloseButton = null;
  var breakdownFrame = 0;
  var mkvFile = null;
  var mkvTracks = [];
  var mkvProbeId = 0;
  var mkvExtractId = 0;
  var mkvProbeController = null;
  var mkvExtractController = null;
  var mkvProbing = false;
  var mkvProbeReady = false;
  var mkvExtracting = false;

  function makeTrack(kind, input, overlay, toggle) {
    return {
      kind: kind,
      input: input,
      overlay: overlay,
      toggle: toggle,
      loaded: false,
      visible: true,
      source: null,
      cues: [],
      requestId: 0
    };
  }

  var primaryTrack = makeTrack(
    "primary",
    primaryInput,
    primaryOverlay,
    primaryToggle
  );
  var translationTrack = makeTrack(
    "translation",
    translationInput,
    translationOverlay,
    translationToggle
  );
  var tracks = [primaryTrack, translationTrack];

  function revokeMediaUrl() {
    if (mediaObjectUrl) {
      URL.revokeObjectURL(mediaObjectUrl);
      mediaObjectUrl = null;
    }
  }

  function isAudioFile(file) {
    if (!file) {
      return false;
    }
    if ((file.type || "").indexOf("audio/") === 0) {
      return true;
    }
    return /\.(mp3|m4a|aac|ogg|oga|wav|flac)$/i.test(file.name || "");
  }

  function resetTrack(track) {
    track.loaded = false;
    track.visible = true;
    track.source = null;
    track.cues = [];
    track.requestId += 1;
    if (track.overlay) {
      track.overlay.innerHTML = "";
      track.overlay.hidden = true;
    }
    if (track.toggle) {
      track.toggle.disabled = true;
      setPressed(track.toggle, false);
    }
  }

  function parseTrackCues(track) {
    track.cues = [];
    if (!track.overlay) {
      return;
    }
    var nodes = track.overlay.querySelectorAll(
      ".player-cue[data-start-ms][data-end-ms]"
    );
    Array.prototype.forEach.call(nodes, function (node) {
      var startMs = Number(node.getAttribute("data-start-ms"));
      var endMs = Number(node.getAttribute("data-end-ms"));
      if (!isFinite(startMs) || !isFinite(endMs) || endMs <= startMs) {
        node.hidden = true;
        return;
      }
      node.hidden = true;
      track.cues.push({
        el: node,
        startMs: startMs,
        endMs: endMs,
        active: false
      });
    });
  }

  function updateTrackCues(track, ms) {
    if (!track.loaded || !track.visible) {
      track.cues.forEach(function (entry) {
        if (entry.active) {
          entry.active = false;
          entry.el.hidden = true;
        }
      });
      return;
    }
    track.cues.forEach(function (entry) {
      var active = entry.startMs <= ms && ms < entry.endMs;
      if (entry.active !== active) {
        entry.active = active;
        entry.el.hidden = !active;
      }
    });
  }

  function updateSubtitleInfo() {
    if (!subtitleInfoEl) {
      return;
    }
    var parts = [];
    if (primaryTrack.loaded) {
      parts.push(
        config("msg-subtitle-cues", "{count} subtitle cues loaded.").replace(
          "{count}",
          String(primaryTrack.cues.length)
        )
      );
    }
    if (translationTrack.loaded) {
      parts.push(
        config(
          "msg-translation-cues",
          "{count} translation cues loaded."
        ).replace("{count}", String(translationTrack.cues.length))
      );
    }
    subtitleInfoEl.textContent = parts.join(" · ");
  }

  function appendCueClone(target, cue) {
    if (!cue || !cue.el) {
      return;
    }
    Array.prototype.forEach.call(cue.el.children, function (child) {
      target.appendChild(child.cloneNode(true));
    });
  }

  function buildTranscriptModel() {
    var showPrimary = primaryTrack.loaded && primaryTrack.visible;
    var showTranslation = translationTrack.loaded && translationTrack.visible;
    if (!showPrimary && !showTranslation) {
      return [];
    }
    var primaryCues = primaryTrack.loaded ? primaryTrack.cues : [];
    var translationCues = translationTrack.loaded
      ? translationTrack.cues
      : [];
    var paired = new Array(translationCues.length);
    var pairsByPrimary = primaryCues.map(function () {
      return [];
    });

    if (showTranslation && primaryCues.length && translationCues.length) {
      translationCues.forEach(function (tc, tIndex) {
        var bestIndex = -1;
        var bestOverlap = 0;
        for (var i = 0; i < primaryCues.length; i++) {
          var pc = primaryCues[i];
          var overlap =
            Math.min(pc.endMs, tc.endMs) - Math.max(pc.startMs, tc.startMs);
          if (overlap > bestOverlap) {
            bestOverlap = overlap;
            bestIndex = i;
          }
        }
        if (bestIndex >= 0) {
          pairsByPrimary[bestIndex].push(tc);
          paired[tIndex] = true;
        }
      });
    }

    var models = [];
    primaryCues.forEach(function (pc, index) {
      var translations = showTranslation ? pairsByPrimary[index] : [];
      if (!showPrimary && translations.length === 0) {
        return;
      }
      models.push({
        primaryCue: pc,
        showPrimaryText: showPrimary,
        translationCues: translations,
        startMs: pc.startMs,
        activeStartMs: pc.startMs,
        primaryAnchored: true
      });
    });
    if (showTranslation) {
      translationCues.forEach(function (tc, index) {
        if (paired[index]) {
          return;
        }
        models.push({
          primaryCue: null,
          showPrimaryText: false,
          translationCues: [tc],
          startMs: tc.startMs,
          activeStartMs: tc.startMs,
          primaryAnchored: false
        });
      });
    }
    models.sort(function (a, b) {
      return a.startMs - b.startMs;
    });
    return models;
  }

  function buildTranscriptRow(model, index) {
    var rowEl = document.createElement("div");
    rowEl.className = "player-transcript-row";
    rowEl.setAttribute("data-transcript-row", "");
    var seekStartMs = model.primaryCue
      ? model.primaryCue.startMs
      : model.translationCues[0].startMs;
    rowEl.setAttribute("data-start-ms", String(seekStartMs));

    var time = formatTime(seekStartMs);
    var timeButton = document.createElement("button");
    timeButton.type = "button";
    timeButton.className = "player-transcript-time";
    timeButton.setAttribute("data-transcript-seek", "");
    timeButton.textContent = time;
    timeButton.setAttribute(
      "aria-label",
      config("msg-jump-to", "Jump to {time}").replace("{time}", time)
    );
    rowEl.appendChild(timeButton);

    var body = document.createElement("div");
    body.className = "player-transcript-body";

    if (model.primaryCue && model.showPrimaryText) {
      var primaryWrap = document.createElement("div");
      primaryWrap.className = "player-transcript-primary";
      appendCueClone(primaryWrap, model.primaryCue);
      body.appendChild(primaryWrap);
    }
    (model.translationCues || []).forEach(function (tc) {
      var translationWrap = document.createElement("div");
      translationWrap.className = "player-transcript-translation";
      appendCueClone(translationWrap, tc);
      body.appendChild(translationWrap);
    });

    rowEl.appendChild(body);
    return {
      el: rowEl,
      index: index,
      startMs: seekStartMs,
      activeStartMs: model.activeStartMs,
      primaryAnchored: model.primaryAnchored
    };
  }

  function scrollTranscriptRowToCenter(rowEl) {
    if (!transcriptList || !transcriptPanel || transcriptPanel.hidden) {
      return;
    }
    var listRect = transcriptList.getBoundingClientRect();
    var rowRect = rowEl.getBoundingClientRect();
    if (!listRect.height) {
      return;
    }
    var target =
      transcriptList.scrollTop +
      (rowRect.top - listRect.top) -
      (listRect.height - rowRect.height) / 2;
    var maxScroll = Math.max(
      0,
      transcriptList.scrollHeight - transcriptList.clientHeight
    );
    target = Math.max(0, Math.min(target, maxScroll));
    var reduce =
      window.matchMedia &&
      window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    if (!reduce && typeof transcriptList.scrollTo === "function") {
      transcriptList.scrollTo({ top: target, behavior: "smooth" });
    } else {
      transcriptList.scrollTop = target;
    }
  }

  function updateTranscriptActive(ms) {
    var activeRow = null;
    transcriptRows.forEach(function (row) {
      if (primaryTrack.loaded) {
        if (row.primaryAnchored && row.activeStartMs <= ms) {
          activeRow = row;
        }
      } else if (row.activeStartMs <= ms) {
        activeRow = row;
      }
    });
    transcriptRows.forEach(function (row) {
      var active = row === activeRow;
      if (row.el.classList.contains("is-active") !== active) {
        row.el.classList.toggle("is-active", active);
      }
    });
    var key = activeRow ? String(activeRow.index) : "";
    if (key !== lastTranscriptActiveKey) {
      lastTranscriptActiveKey = key;
      if (
        activeRow &&
        transcriptOpen &&
        transcriptPanel &&
        !transcriptPanel.hidden
      ) {
        scrollTranscriptRowToCenter(activeRow.el);
      }
    }
  }

  function renderTranscript() {
    if (!transcriptList) {
      return;
    }
    transcriptRows = [];
    transcriptList.innerHTML = "";
    var models = buildTranscriptModel();
    var fragment = document.createDocumentFragment();
    models.forEach(function (model, index) {
      var row = buildTranscriptRow(model, index);
      transcriptRows.push(row);
      fragment.appendChild(row.el);
    });
    transcriptList.appendChild(fragment);
    if (transcriptEmpty) {
      transcriptEmpty.hidden = transcriptRows.length > 0;
    }
    transcriptList.hidden = transcriptRows.length === 0;
    if (
      transcriptRows.length > 0 &&
      window.htmx &&
      typeof window.htmx.process === "function"
    ) {
      window.htmx.process(transcriptList);
    }
    lastTranscriptActiveKey = "";
    updateTranscriptActive(currentMs());
  }

  function updateAllCues(seconds) {
    var current = Number(seconds);
    if (!isFinite(current) || current < 0) {
      current = 0;
    }
    var ms = Math.round(current * 1000);
    tracks.forEach(function (track) {
      updateTrackCues(track, ms);
    });
    updateTranscriptActive(ms);
  }

  function applyLoadedTrack(track, data, source) {
    track.loaded = true;
    track.visible = true;
    track.source = source || null;
    if (track.toggle) {
      track.toggle.disabled = false;
      setPressed(track.toggle, true);
    }
    if (track.overlay) {
      track.overlay.innerHTML = (data && data.html) || "";
      if (window.htmx && typeof window.htmx.process === "function") {
        window.htmx.process(track.overlay);
      }
      track.overlay.hidden = false;
    }
    parseTrackCues(track);
    updateTrackCues(track, currentMs());
  }

  function readJsonResponse(response) {
    return response
      .json()
      .catch(function () {
        return null;
      })
      .then(function (data) {
        return { ok: response.ok, data: data };
      });
  }

  function loadTrack(track, file) {
    showError("");
    track.requestId += 1;
    var requestId = track.requestId;
    if (!file) {
      resetTrack(track);
      updateSubtitleInfo();
      if (track === primaryTrack) {
        updateBreakdown();
      }
      renderTranscript();
      updateAllCues(media.currentTime || 0);
      setStatus("");
      return;
    }
    setStatus(config("msg-subtitle-reading", "Reading subtitles…"));
    var url =
      track.kind === "translation"
        ? "/player/subtitles?track=translation"
        : "/player/subtitles";
    fetch(url, {
      method: "POST",
      headers: { "Content-Type": "application/octet-stream" },
      body: file
    })
      .then(readJsonResponse)
      .then(function (result) {
        if (requestId !== track.requestId) {
          return;
        }
        if (!result.ok || !result.data || !result.data.ok) {
          var errorMessage =
            result.data && result.data.error
              ? result.data.error
              : config(
                  "msg-subtitle-error",
                  "The subtitles could not be loaded."
                );
          setStatus("");
          showError(errorMessage);
          return;
        }
        applyLoadedTrack(track, result.data, "sidecar");
        if (track === primaryTrack) {
          updateBreakdown();
        }
        updateSubtitleInfo();
        renderTranscript();
        updateAllCues(media.currentTime || 0);
        var count = Number(result.data.cue_count) || track.cues.length;
        var template =
          track.kind === "translation"
            ? config(
                "msg-translation-cues",
                "{count} translation cues loaded."
              )
            : config("msg-subtitle-cues", "{count} subtitle cues loaded.");
        setStatus(template.replace("{count}", String(count)));
      })
      .catch(function () {
        if (requestId !== track.requestId) {
          return;
        }
        setStatus("");
        showError(
          config("msg-subtitle-error", "The subtitles could not be loaded.")
        );
      });
  }

  function isMkvFile(file) {
    if (!file) {
      return false;
    }
    var name = String(file.name || "").toLowerCase();
    if (/\.(mkv|mka)$/.test(name)) {
      return true;
    }
    var type = String(file.type || "").toLowerCase();
    return (
      type === "video/x-matroska" ||
      type === "audio/x-matroska" ||
      type === "video/matroska"
    );
  }

  function setMkvStatus(text) {
    if (mkvStatusEl) {
      mkvStatusEl.textContent = text || "";
    }
  }

  function mkvTrackSupported(track) {
    return !!(track && track.supported && !track.unsupported);
  }

  function mkvTrackByNumber(value) {
    for (var i = 0; i < mkvTracks.length; i += 1) {
      if (String(mkvTracks[i].track_number) === String(value)) {
        return mkvTracks[i];
      }
    }
    return null;
  }

  function mkvUnsupportedReason(track) {
    if (!track || !track.unsupported) {
      return "";
    }
    if (track.unsupported === "image_subtitle") {
      return config(
        "msg-mkv-reason-image",
        "image subtitle, not supported"
      );
    }
    if (track.unsupported === "unsupported_compression") {
      return config(
        "msg-mkv-reason-compression",
        "compression not supported"
      );
    }
    return config("msg-mkv-reason-codec", "codec not supported");
  }

  function formatMkvTrackLabel(track) {
    var parts = ["#" + track.track_number];
    if (track.language) {
      parts.push(track.language);
    }
    if (track.name) {
      parts.push(track.name);
    }
    if (track.codec) {
      parts.push(track.codec);
    }
    var flags = [];
    if (track.is_default) {
      flags.push(config("label-mkv-default", "Default"));
    }
    if (track.is_forced) {
      flags.push(config("label-mkv-forced", "Forced"));
    }
    var label = parts.join(" · ");
    if (flags.length) {
      label += " [" + flags.join(", ") + "]";
    }
    if (!mkvTrackSupported(track)) {
      label += " – " + mkvUnsupportedReason(track);
    }
    return label;
  }

  function appendMkvNoneOption(select) {
    if (!select) {
      return;
    }
    var option = document.createElement("option");
    option.value = "";
    option.textContent = config("label-mkv-none", "None");
    select.appendChild(option);
  }

  function resetMkvSelects() {
    [mkvPrimarySelect, mkvTranslationSelect].forEach(function (select) {
      if (!select) {
        return;
      }
      select.innerHTML = "";
      appendMkvNoneOption(select);
      select.disabled = true;
    });
    if (mkvApplyButton) {
      mkvApplyButton.disabled = true;
    }
  }

  function fillMkvSelect(select, tracks) {
    if (!select) {
      return;
    }
    select.innerHTML = "";
    appendMkvNoneOption(select);
    tracks.forEach(function (track) {
      var option = document.createElement("option");
      option.value = String(track.track_number);
      option.textContent = formatMkvTrackLabel(track);
      option.disabled = !mkvTrackSupported(track);
      select.appendChild(option);
    });
    select.disabled = false;
  }

  function pickMkvDefaultTrack(tracks, excludeValue, preferredLanguages) {
    var candidates = tracks.filter(function (track) {
      return (
        mkvTrackSupported(track) &&
        String(track.track_number) !== String(excludeValue)
      );
    });
    if (!candidates.length) {
      return "";
    }
    var best = candidates[0];
    var bestScore = -1;
    candidates.forEach(function (track) {
      var language = String(track.language || "").toLowerCase();
      var score = 0;
      if (!track.is_forced) {
        score += 4;
      }
      if (track.is_default) {
        score += 2;
      }
      for (var i = 0; i < preferredLanguages.length; i += 1) {
        var preferred = preferredLanguages[i];
        if (
          language === preferred ||
          language.indexOf(preferred + "-") === 0 ||
          language.indexOf(preferred + "_") === 0
        ) {
          score += 3;
          break;
        }
      }
      if (score > bestScore) {
        bestScore = score;
        best = track;
      }
    });
    return String(best.track_number);
  }

  function updateMkvApplyState() {
    if (!mkvApplyButton) {
      return;
    }
    var primary = mkvPrimarySelect ? mkvPrimarySelect.value : "";
    var translation = mkvTranslationSelect ? mkvTranslationSelect.value : "";
    var enabled =
      !mkvProbing &&
      !mkvExtracting &&
      mkvProbeReady &&
      (primary !== "" || translation !== "") &&
      primary !== translation;
    mkvApplyButton.disabled = !enabled;
  }

  function syncMkvSelections(changedKind) {
    if (!mkvPrimarySelect || !mkvTranslationSelect) {
      return;
    }
    if (
      mkvPrimarySelect.value &&
      mkvPrimarySelect.value === mkvTranslationSelect.value
    ) {
      if (changedKind === "translation") {
        mkvPrimarySelect.value = "";
      } else {
        mkvTranslationSelect.value = "";
      }
    }
    var primaryValue = mkvPrimarySelect.value;
    var translationValue = mkvTranslationSelect.value;
    [
      [mkvPrimarySelect, translationValue],
      [mkvTranslationSelect, primaryValue]
    ].forEach(function (pair) {
      var select = pair[0];
      var otherValue = pair[1];
      Array.prototype.forEach.call(select.options, function (option) {
        if (!option.value) {
          return;
        }
        var track = mkvTrackByNumber(option.value);
        if (track) {
          option.disabled =
            !mkvTrackSupported(track) || option.value === otherValue;
        }
      });
    });
    updateMkvApplyState();
  }

  function populateMkvTracks() {
    resetMkvSelects();
    var supported = mkvTracks.filter(mkvTrackSupported);
    if (!supported.length) {
      setMkvStatus(
        config(
          "msg-mkv-no-tracks",
          "No text subtitle tracks were found in this MKV. Image subtitles such as PGS or VobSub are not supported."
        )
      );
      return;
    }
    fillMkvSelect(mkvPrimarySelect, mkvTracks);
    fillMkvSelect(mkvTranslationSelect, mkvTracks);
    var primaryDefault = pickMkvDefaultTrack(mkvTracks, "", [
      "ger",
      "deu",
      "de"
    ]);
    var translationDefault = pickMkvDefaultTrack(
      mkvTracks,
      primaryDefault,
      ["eng", "en"]
    );
    if (mkvPrimarySelect) {
      mkvPrimarySelect.value = primaryDefault;
    }
    if (mkvTranslationSelect) {
      mkvTranslationSelect.value = translationDefault;
    }
    setMkvStatus("");
    syncMkvSelections();
  }

  function abortMkvRequests() {
    if (mkvProbeController) {
      mkvProbeController.abort();
      mkvProbeController = null;
    }
    if (mkvExtractController) {
      mkvExtractController.abort();
      mkvExtractController = null;
    }
  }

  function clearMkvForNewMedia() {
    mkvProbeId += 1;
    mkvExtractId += 1;
    abortMkvRequests();
    mkvFile = null;
    mkvTracks = [];
    mkvProbing = false;
    mkvProbeReady = false;
    mkvExtracting = false;
    if (mkvPanel) {
      mkvPanel.hidden = true;
    }
    resetMkvSelects();
    setMkvStatus("");
    var resetAny = false;
    tracks.forEach(function (track) {
      if (track.source === "mkv") {
        resetTrack(track);
        resetAny = true;
      }
    });
    if (resetAny) {
      updateSubtitleInfo();
      updateBreakdown();
      renderTranscript();
      updateAllCues(media.currentTime || 0);
    }
  }

  function startMkvProbe(file) {
    if (!mkvPanel || !file) {
      return;
    }
    mkvFile = file;
    mkvPanel.hidden = false;
    mkvProbing = true;
    mkvProbeReady = false;
    mkvExtracting = false;
    mkvTracks = [];
    resetMkvSelects();
    setMkvStatus(
      config("msg-mkv-reading", "Reading MKV subtitle tracks…")
    );
    var requestId = ++mkvProbeId;
    var controller = new AbortController();
    mkvProbeController = controller;
    var sizes = [];
    [2 * 1024 * 1024, 8 * 1024 * 1024, 32 * 1024 * 1024].forEach(
      function (limit) {
        var actual = Math.min(limit, file.size);
        if (actual > 0 && sizes.indexOf(actual) < 0) {
          sizes.push(actual);
        }
      }
    );
    var attempt = 0;

    function fail(message) {
      if (requestId !== mkvProbeId) {
        return;
      }
      mkvProbing = false;
      mkvProbeReady = false;
      mkvProbeController = null;
      resetMkvSelects();
      setMkvStatus("");
      showError(
        message || config("msg-mkv-error", "The MKV subtitle tracks could not be read.")
      );
    }

    function run() {
      if (requestId !== mkvProbeId) {
        return;
      }
      var size = sizes[attempt];
      fetch("/player/mkv/tracks", {
        method: "POST",
        headers: { "Content-Type": "application/octet-stream" },
        body: file.slice(0, size),
        signal: controller.signal
      })
        .then(readJsonResponse)
        .then(function (result) {
          if (requestId !== mkvProbeId) {
            return;
          }
          if (!result.ok || !result.data || !result.data.ok) {
            fail(result.data && result.data.error);
            return;
          }
          if (result.data.need_more) {
            attempt += 1;
            if (attempt < sizes.length) {
              run();
              return;
            }
            fail();
            return;
          }
          mkvProbing = false;
          mkvProbeReady = true;
          mkvProbeController = null;
          mkvTracks = Array.isArray(result.data.tracks)
            ? result.data.tracks
            : [];
          populateMkvTracks();
        })
        .catch(function (error) {
          if (
            requestId !== mkvProbeId ||
            (error && error.name === "AbortError")
          ) {
            return;
          }
          fail();
        });
    }

    if (!sizes.length) {
      fail();
      return;
    }
    run();
  }

  function reenableMkvControls() {
    mkvExtracting = false;
    if (mkvProbeReady) {
      if (mkvPrimarySelect) {
        mkvPrimarySelect.disabled = false;
      }
      if (mkvTranslationSelect) {
        mkvTranslationSelect.disabled = false;
      }
    }
    syncMkvSelections();
  }

  function applyMkvTracks() {
    if (!mkvFile || mkvExtracting || !mkvProbeReady) {
      return;
    }
    var primaryValue = mkvPrimarySelect ? mkvPrimarySelect.value : "";
    var translationValue = mkvTranslationSelect
      ? mkvTranslationSelect.value
      : "";
    if (!primaryValue && !translationValue) {
      return;
    }
    if (primaryValue && primaryValue === translationValue) {
      return;
    }
    showError("");
    if (mkvExtractController) {
      mkvExtractController.abort();
      mkvExtractController = null;
    }
    var requestId = ++mkvExtractId;
    var controller = new AbortController();
    mkvExtractController = controller;
    mkvExtracting = true;
    if (mkvPrimarySelect) {
      mkvPrimarySelect.disabled = true;
    }
    if (mkvTranslationSelect) {
      mkvTranslationSelect.disabled = true;
    }
    updateMkvApplyState();
    setMkvStatus(
      config("msg-mkv-reading-subtitles", "Reading embedded subtitles…")
    );
    var query = [];
    if (primaryValue) {
      query.push("primary=" + encodeURIComponent(primaryValue));
    }
    if (translationValue) {
      query.push("translation=" + encodeURIComponent(translationValue));
    }
    fetch("/player/mkv/extract?" + query.join("&"), {
      method: "POST",
      headers: { "Content-Type": "application/octet-stream" },
      body: mkvFile,
      signal: controller.signal
    })
      .then(readJsonResponse)
      .then(function (result) {
        if (requestId !== mkvExtractId) {
          return;
        }
        mkvExtracting = false;
        mkvExtractController = null;
        if (!result.ok || !result.data || !result.data.ok) {
          reenableMkvControls();
          setMkvStatus("");
          showError(
            result.data && result.data.error
              ? result.data.error
              : config(
                  "msg-mkv-subtitles-error",
                  "The selected MKV subtitles could not be loaded."
                )
          );
          return;
        }
        if (result.data.primary) {
          applyLoadedTrack(primaryTrack, result.data.primary, "mkv");
        } else {
          resetTrack(primaryTrack);
        }
        if (result.data.translation) {
          applyLoadedTrack(
            translationTrack,
            result.data.translation,
            "mkv"
          );
        } else {
          resetTrack(translationTrack);
        }
        updateSubtitleInfo();
        updateBreakdown();
        renderTranscript();
        updateAllCues(media.currentTime || 0);
        reenableMkvControls();
        var loadedMessage = config(
          "msg-mkv-loaded",
          "Embedded MKV subtitles loaded."
        );
        setMkvStatus(loadedMessage);
        setStatus(loadedMessage);
      })
      .catch(function (error) {
        if (
          requestId !== mkvExtractId ||
          (error && error.name === "AbortError")
        ) {
          return;
        }
        mkvExtracting = false;
        mkvExtractController = null;
        reenableMkvControls();
        setMkvStatus("");
        showError(
          config(
            "msg-mkv-subtitles-error",
            "The selected MKV subtitles could not be loaded."
          )
        );
      });
  }

  if (mkvPrimarySelect) {
    mkvPrimarySelect.addEventListener("change", function () {
      syncMkvSelections("primary");
    });
  }
  if (mkvTranslationSelect) {
    mkvTranslationSelect.addEventListener("change", function () {
      syncMkvSelections("translation");
    });
  }
  if (mkvApplyButton) {
    mkvApplyButton.addEventListener("click", applyMkvTracks);
  }

  function applyTrackVisibility(track) {
    if (track.overlay) {
      track.overlay.hidden = !track.loaded || !track.visible;
    }
    updateAllCues(media.currentTime || 0);
    renderTranscript();
  }

  function toggleTrack(track) {
    if (!track.loaded || !track.toggle || track.toggle.disabled) {
      return;
    }
    track.visible = !track.visible;
    setPressed(track.toggle, track.visible);
    applyTrackVisibility(track);
  }

  function applyTranscriptVisibility() {
    transcriptOpen = focusMode || transcriptUserOpen;
    if (transcriptPanel) {
      transcriptPanel.hidden = !transcriptOpen;
    }
    if (playerLayout) {
      playerLayout.classList.toggle("has-transcript", transcriptOpen);
    }
    if (transcriptOpen) {
      renderTranscript();
    }
  }

  function setFocusMode(enabled) {
    if (enabled && (!mediaObjectUrl || !media.getAttribute("src"))) {
      return;
    }
    focusMode = !!enabled;
    setPressed(focusButton, focusMode);
    if (focusExitButton) {
      focusExitButton.hidden = !focusMode;
    }
    document.body.classList.toggle("player-focus-mode", focusMode);
    applyTranscriptVisibility();
    syncFocusPanelClose();
  }

  function panelHasContent() {
    return !!(termPanel && termPanel.innerHTML.trim() !== "");
  }

  function closeTermPanel() {
    if (termPanel) {
      termPanel.innerHTML = "";
    }
    syncFocusPanelClose();
  }

  function syncFocusPanelClose() {
    if (!termPanel) {
      return;
    }
    if (focusPanelCloseButton && !termPanel.contains(focusPanelCloseButton)) {
      focusPanelCloseButton = null;
    }
    var shouldShow = focusMode && panelHasContent();
    if (shouldShow) {
      if (!focusPanelCloseButton) {
        var button = document.createElement("button");
        button.type = "button";
        button.className = "player-focus-panel-close";
        button.setAttribute("data-player-focus-panel-close", "");
        button.setAttribute("aria-label", config("label-close", "Close"));
        button.title = config("label-close", "Close");
        button.textContent = "×";
        button.addEventListener("click", closeTermPanel);
        focusPanelCloseButton = button;
        termPanel.insertBefore(button, termPanel.firstChild);
      }
    } else if (focusPanelCloseButton) {
      if (focusPanelCloseButton.parentNode) {
        focusPanelCloseButton.parentNode.removeChild(focusPanelCloseButton);
      }
      focusPanelCloseButton = null;
    }
  }

  function updateBreakdown() {
    if (!breakdownSection || !primaryOverlay) {
      return;
    }
    if (!primaryTrack.loaded) {
      breakdownSection.hidden = true;
      return;
    }
    var statusByKey = {};
    var words = primaryOverlay.querySelectorAll(".word[data-key]");
    Array.prototype.forEach.call(words, function (word) {
      var key = word.getAttribute("data-key");
      if (!key) {
        return;
      }
      var status = "unknown";
      if (word.classList.contains("status-known")) {
        status = "known";
      } else if (word.classList.contains("status-learning")) {
        status = "learning";
      } else if (word.classList.contains("status-ignored")) {
        status = "ignored";
      }
      statusByKey[key] = status;
    });
    var counts = { known: 0, learning: 0, unknown: 0, ignored: 0 };
    Object.keys(statusByKey).forEach(function (key) {
      counts[statusByKey[key]] += 1;
    });
    var total =
      counts.known + counts.learning + counts.unknown + counts.ignored;
    breakdownSection.hidden = total === 0;
    if (total === 0) {
      return;
    }
    ["known", "learning", "unknown", "ignored"].forEach(function (kind) {
      if (breakdownCounts[kind]) {
        breakdownCounts[kind].textContent = String(counts[kind]);
      }
      var segment = breakdownSegs[kind];
      if (segment) {
        if (counts[kind] > 0) {
          segment.hidden = false;
          segment.style.flexGrow = String(counts[kind]);
          segment.style.flexBasis = "0";
        } else {
          segment.hidden = true;
          segment.style.flexGrow = "0";
        }
      }
    });
    if (breakdownTotalEl) {
      breakdownTotalEl.textContent = config(
        "msg-breakdown-total",
        "{count} distinct words in subtitles"
      ).replace("{count}", String(total));
    }
  }

  function scheduleBreakdownUpdate() {
    if (breakdownFrame) {
      return;
    }
    breakdownFrame = window.requestAnimationFrame(function () {
      breakdownFrame = 0;
      updateBreakdown();
    });
  }

  function seekFromTranscriptRow(rowEl) {
    if (!mediaObjectUrl || !media.getAttribute("src")) {
      showError(
        config(
          "msg-no-media",
          "Please choose a local video or audio file first."
        )
      );
      return;
    }
    var startMs = Number(rowEl.getAttribute("data-start-ms"));
    if (!isFinite(startMs) || startMs < 0) {
      return;
    }
    showError("");
    media.currentTime = startMs / 1000;
    updateAllCues(media.currentTime || 0);
  }

  function tick() {
    rafId = 0;
    updateAllCues(media.currentTime);
    if (!media.paused && !media.ended && !media.error) {
      rafId = window.requestAnimationFrame(tick);
    }
  }

  function startTick() {
    updateAllCues(media.currentTime);
    if (!rafId && !media.paused && !media.ended) {
      rafId = window.requestAnimationFrame(tick);
    }
  }

  function stopTick() {
    if (rafId) {
      window.cancelAnimationFrame(rafId);
      rafId = 0;
    }
    updateAllCues(media.currentTime);
  }

  media.addEventListener("play", startTick);
  media.addEventListener("pause", stopTick);
  media.addEventListener("ended", stopTick);
  media.addEventListener("seeked", function () {
    updateAllCues(media.currentTime);
  });
  media.addEventListener("timeupdate", function () {
    if (media.paused) {
      updateAllCues(media.currentTime);
    }
  });
  media.addEventListener("loadedmetadata", function () {
    updateAllCues(media.currentTime);
  });
  media.addEventListener("error", function () {
    if (!mediaObjectUrl) {
      return;
    }
    showError(
      config(
        "msg-unsupported",
        "This file cannot be played in the browser. Try MP4, WebM, MP3, M4A, or OGG; MKV playback depends on browser codec support, but embedded MKV subtitles can still be loaded below."
      )
    );
    setStatus("");
  });

  mediaInput.addEventListener("change", function () {
    var file = mediaInput.files && mediaInput.files[0];
    showError("");
    revokeMediaUrl();
    clearMkvForNewMedia();
    if (!file) {
      if (focusMode) {
        setFocusMode(false);
      }
      media.removeAttribute("src");
      media.load();
      stage.hidden = true;
      if (emptyState) {
        emptyState.hidden = false;
      }
      if (titleEl) {
        titleEl.textContent = "";
      }
      if (focusButton) {
        focusButton.disabled = true;
        setPressed(focusButton, false);
      }
      setStatus("");
      stopTick();
      return;
    }
    mediaObjectUrl = URL.createObjectURL(file);
    media.src = mediaObjectUrl;
    media.load();
    stage.hidden = false;
    stage.setAttribute("data-media-kind", isAudioFile(file) ? "audio" : "video");
    if (emptyState) {
      emptyState.hidden = true;
    }
    if (titleEl) {
      titleEl.textContent = file.name || "";
    }
    if (focusButton) {
      focusButton.disabled = false;
    }
    setStatus(
      config("msg-media-loaded", "Media ready: {name}").replace(
        "{name}",
        file.name || ""
      )
    );
    updateAllCues(media.currentTime || 0);
    if (isMkvFile(file)) {
      startMkvProbe(file);
    }
  });

  if (primaryInput) {
    primaryInput.addEventListener("change", function () {
      loadTrack(
        primaryTrack,
        primaryInput.files && primaryInput.files[0]
      );
    });
  }
  if (translationInput) {
    translationInput.addEventListener("change", function () {
      loadTrack(
        translationTrack,
        translationInput.files && translationInput.files[0]
      );
    });
  }
  if (primaryToggle) {
    primaryToggle.addEventListener("click", function () {
      toggleTrack(primaryTrack);
    });
  }
  if (translationToggle) {
    translationToggle.addEventListener("click", function () {
      toggleTrack(translationTrack);
    });
  }
  if (transcriptToggle) {
    transcriptToggle.addEventListener("click", function () {
      if (focusMode) {
        return;
      }
      transcriptUserOpen = !transcriptUserOpen;
      setPressed(transcriptToggle, transcriptUserOpen);
      applyTranscriptVisibility();
    });
  }
  if (focusButton) {
    focusButton.addEventListener("click", function () {
      if (focusButton.disabled) {
        return;
      }
      setFocusMode(!focusMode);
    });
  }
  if (focusExitButton) {
    focusExitButton.addEventListener("click", function () {
      setFocusMode(false);
    });
  }
  if (transcriptList) {
    transcriptList.addEventListener("click", function (event) {
      var target = event.target;
      if (!target || !target.closest) {
        return;
      }
      if (target.closest(".word")) {
        return;
      }
      var row = target.closest("[data-transcript-row]");
      if (!row) {
        return;
      }
      event.preventDefault();
      seekFromTranscriptRow(row);
    });
  }

  if (termPanel && window.MutationObserver) {
    new MutationObserver(function () {
      syncFocusPanelClose();
    }).observe(termPanel, { childList: true });
  }
  if (primaryOverlay && window.MutationObserver) {
    new MutationObserver(scheduleBreakdownUpdate).observe(primaryOverlay, {
      subtree: true,
      attributes: true,
      attributeFilter: ["class", "data-key"],
      childList: true
    });
  }

  document.addEventListener(
    "keydown",
    function (event) {
      if (
        !focusMode ||
        event.key !== "Escape" ||
        event.ctrlKey ||
        event.metaKey ||
        event.altKey
      ) {
        return;
      }
      var lookup = document.getElementById("quick-lookup");
      if (lookup && !lookup.hidden) {
        return;
      }
      event.preventDefault();
      event.stopPropagation();
      if (panelHasContent()) {
        closeTermPanel();
      } else {
        setFocusMode(false);
      }
    },
    true
  );

  function updateFullscreenButton() {
    if (!fullscreenButton) {
      return;
    }
    var active = document.fullscreenElement === stage;
    fullscreenButton.textContent = active
      ? config("label-exit-fullscreen", "Exit fullscreen")
      : config("label-fullscreen", "Fullscreen");
    fullscreenButton.setAttribute("aria-pressed", active ? "true" : "false");
  }

  if (fullscreenButton) {
    if (!stage.requestFullscreen) {
      fullscreenButton.hidden = true;
    } else {
      fullscreenButton.hidden = false;
      fullscreenButton.addEventListener("click", function () {
        if (document.fullscreenElement === stage) {
          if (document.exitFullscreen) {
            document.exitFullscreen();
          }
        } else {
          stage.requestFullscreen().catch(function () {});
        }
      });
      document.addEventListener("fullscreenchange", updateFullscreenButton);
      updateFullscreenButton();
    }
  }

  resetTrack(primaryTrack);
  resetTrack(translationTrack);
  if (mkvPanel) {
    mkvPanel.hidden = true;
  }
  resetMkvSelects();
  if (transcriptToggle) {
    setPressed(transcriptToggle, false);
  }
  if (focusButton) {
    focusButton.disabled = true;
    setPressed(focusButton, false);
  }
  if (focusExitButton) {
    focusExitButton.hidden = true;
  }
  applyTranscriptVisibility();
  renderTranscript();
  updateBreakdown();
  syncFocusPanelClose();
  window.addEventListener("pagehide", function () {
    abortMkvRequests();
    revokeMediaUrl();
  });
})();
