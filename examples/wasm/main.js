// Ensure GPUCanvasContext matches wasm-bindgen instanceof checks even when
// wrapped by browser extensions (e.g. devtools/installHook) or unexposed on window.
(function ensureGPUCanvasContext() {
  if (typeof window === "undefined") return;
  if (typeof window.GPUCanvasContext === "undefined") {
    class GPUCanvasContext {}
    Object.defineProperty(GPUCanvasContext, Symbol.hasInstance, {
      value: (inst) =>
        inst
        && (inst.constructor?.name === "GPUCanvasContext" || typeof inst.configure === "function"),
      configurable: true,
    });
    window.GPUCanvasContext = GPUCanvasContext;
  } else {
    try {
      const Target = window.GPUCanvasContext;
      Object.defineProperty(Target, Symbol.hasInstance, {
        value: (inst) =>
          inst && (
            inst.constructor === Target
            || inst.constructor?.name === "GPUCanvasContext"
            || typeof inst.configure === "function"
          ),
        configurable: true,
      });
    } catch (_) {}
  }
})();

import { CanvasRenderer, inspect_texture } from "./pkg/eidolon.js";

// ---- DOM ----
const fileInput = document.getElementById("file-input");
const fileName = document.getElementById("file-name");
const btnClearSkin = document.getElementById("btn-clear-skin");
const accessoryInput = document.getElementById("accessory-input");
const accessoryFileName = document.getElementById("accessory-file-name");
const btnUploadAccessory = document.getElementById("btn-upload-accessory");
const accessoryModeWrap = document.getElementById("accessory-mode-wrap");
const selectAccessoryMode = document.getElementById("select-accessory-mode");
const btnClearAccessory = document.getElementById("btn-clear-accessory");
const resultDiv = document.getElementById("result");
const resultHint = document.getElementById("result-hint");
const cameraViewSelect = document.getElementById("select-camera-view");
const animationSelect = document.getElementById("select-animation");
const skinTypeSelect = document.getElementById("select-skin-type");
const inputElytraPitch = document.getElementById("input-elytra-pitch");
const inputElytraSpread = document.getElementById("input-elytra-spread");
const outputElytraPitch = document.getElementById("output-elytra-pitch");
const outputElytraSpread = document.getElementById("output-elytra-spread");
const btnExport = document.getElementById("btn-export");
const btnExportText = document.getElementById("btn-export-text");
const btnCopy = document.getElementById("btn-copy");
const inputSizeW = document.getElementById("input-size-w");
const inputSizeH = document.getElementById("input-size-h");
const sizePresets = document.getElementById("size-presets");
const formatPresets = document.getElementById("format-presets");
const selectExportFormat = document.getElementById("select-export-format");
const inputBgCustom = document.getElementById("input-bg-custom");
const inputBgAlpha = document.getElementById("input-bg-alpha");
const bgPresets = document.getElementById("bg-presets");
const inputBgImage = document.getElementById("input-bg-image");
const inputBgPanorama = document.getElementById("input-bg-panorama");
const btnBgClear = document.getElementById("btn-bg-clear");
const selectBgFit = document.getElementById("select-bg-fit");
const bgStatus = document.getElementById("bg-status");
const btnPlay = document.getElementById("btn-play");
const inputPlaybackPosition = document.getElementById("input-playback-position");
const outputPlaybackPosition = document.getElementById("output-playback-position");
const selectSpeed = document.getElementById("select-speed");
const inputLoop = document.getElementById("input-loop");
const btnResetElytra = document.getElementById("btn-reset-elytra");
const inputNametag = document.getElementById("input-nametag");
const inputNametagSeeThrough = document.getElementById("input-nametag-see-through");
const inputHideInner = document.getElementById("input-hide-inner");
const inputHideOuter = document.getElementById("input-hide-outer");
const bodyPartInputs = [...document.querySelectorAll("[data-body-part]")];

const canvas = document.createElement("canvas");
canvas.style.display = "block";
canvas.style.maxWidth = "100%";
canvas.style.height = "auto";
canvas.style.background = "transparent";
resultDiv.appendChild(canvas);

/** @type {CanvasRenderer | null} */
let renderer = null;
/** The ID of the character on stage, or `null` while there is nothing to show. */
let characterId = null;
/** @type {Uint8Array | null} */
let skinBytes = null;
/** @type {Uint8Array | null} */
let accessoryBytes = null;
let elytraOverridden = false;

function hasModel() {
  return characterId !== null;
}

// Every character needs a skin, so an accessory without one hangs on a blank skin whose parts are
// all hidden.
function blankSkin() {
  const blank = document.createElement("canvas");
  blank.width = 64;
  blank.height = 64;
  const png = atob(blank.toDataURL("image/png").split(",")[1]);
  return Uint8Array.from(png, (char) => char.charCodeAt(0));
}

/**
 * Put `skin` and `accessory` (PNG bytes or `null`) on the character, creating or removing it as
 * needed. The previous character stays when a texture is rejected.
 */
function dressCharacter(skin, accessory) {
  if (!skin && !accessory) {
    renderer.clear_characters();
    characterId = null;
  } else {
    const body = skin ?? blankSkin();
    const isNew = characterId === null;
    const id = isNew ? renderer.add_character(body, skinTypeSelect.value) : characterId;
    try {
      if (!isNew) renderer.set_character_skin(id, body, skinTypeSelect.value);
      if (!accessory) {
        renderer.clear_character_cape(id);
      } else if (selectAccessoryMode.value === "elytra") {
        renderer.set_character_elytra(id, accessory);
      } else {
        renderer.set_character_cape(id, accessory);
      }
    } catch (e) {
      if (isNew) renderer.remove_character(id);
      throw e;
    }
    characterId = id;
    if (isNew) {
      framedScale = renderer.camera_scale();
      camera.scale = framedScale;
      applyCameraView();
      startAnimation(playback.time);
      if (elytraOverridden) syncElytraAngles();
      syncNametag();
    }
  }
  skinBytes = skin;
  accessoryBytes = accessory;
  syncBodyVisibility();
  updateModelActiveState();
}

function updateModelActiveState() {
  const active = hasModel();
  if (active) {
    resultHint.classList.add("hidden");
    btnCopy.disabled = false;
    btnExport.disabled = false;
    inputSizeW.disabled = false;
    inputSizeH.disabled = false;
    resultDiv.style.cursor = "grab";
  } else {
    resultHint.classList.remove("hidden");
    btnCopy.disabled = true;
    btnExport.disabled = true;
    inputSizeW.disabled = true;
    inputSizeH.disabled = true;
    resultDiv.style.cursor = "default";
  }
}

// Camera state
const camera = { yaw: 180, pitch: 90, scale: 1.0 };
/** The zoom at which the renderer framed the character when it was added. */
let framedScale = 1.0;
let customOrbit = null;
const bg = { r: 0, g: 0, b: 0, a: 0 };
const reduceMotion = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
const playback = {
  playing: !reduceMotion,
  speed: 1,
  time: 0,
  duration: 4,
  loop: true,
  lastTimestamp: null,
  /** The position of the renderer's clock, which never wraps, at which the animation started. */
  start: 0,
};

// ---- Init ----
async function boot() {
  if (typeof window !== "undefined" && !window.isSecureContext) {
    showError(
      "Insecure Context (WebGPU disabled)",
      `WebGPU is only available over HTTPS or localhost. Current origin: ${window.location.origin}. Please open http://localhost:${
        window.location.port || "5173"
      } instead of IP address.`,
    );
    return;
  }

  // Fallback to WebGL2 when navigator.gpu is unavailable.
  // wgpu automatically detects and falls back to WebGL2 on wasm32.
  try {
    console.log("Initializing WebGPU renderer…");
    renderer = await CanvasRenderer.new(canvas);
    window.__eidolon_renderer = renderer;
    resizeCanvas();
    setActivePreset(bgPresets.querySelector(".bg-swatch.transparent"));
    syncBackground();
    renderer.set_animation_speed(playback.speed);
    renderer.set_animation_playing(playback.playing);
    updatePlaybackControls();
    updateElytraAngleOutputs();
    cameraViewSelect.disabled = false;
    resultDiv.dataset.rendererReady = "true";
    console.log("Renderer ready");
    requestAnimationFrame(frame);
  } catch (e) {
    showError("Renderer initialization failed. Ensure WebGPU or WebGL2 is supported.", String(e));
  }
}

// ---- Canvas sizing ----
function resizeCanvas() {
  const rect = resultDiv.getBoundingClientRect();
  const dpr = window.devicePixelRatio || 1;
  const w = Math.floor(rect.width * dpr);
  const h = Math.max(1, Math.floor(rect.width * 0.75 * dpr));
  if (canvas.width !== w || canvas.height !== h) {
    canvas.width = w;
    canvas.height = h;
    canvas.style.width = rect.width + "px";
    if (renderer) renderer.resize(w, h);
  }
}
window.addEventListener("resize", resizeCanvas);

// ---- rAF render loop ----
function frame(timestamp) {
  if (renderer && !window.__eidolon_suspend_raf) {
    if (hasModel()) {
      const wasPlaying = playback.playing;
      if (playback.lastTimestamp != null) {
        const deltaSeconds = Math.max(0, (timestamp - playback.lastTimestamp) / 1000);
        try {
          renderer.advance_animation(deltaSeconds);
        } catch (e) {
          console.error("Animation advance failed:", e);
        }
      }
      playback.lastTimestamp = timestamp;
      if (renderer.animation_finished()) renderer.set_animation_playing(false);
      playback.time = animationTime();
      playback.playing = renderer.animation_playing();
      if (playback.playing !== wasPlaying) updatePlayButton();
      showElytraAngles();
      updatePlaybackPosition();

      try {
        renderer.render_frame();
      } catch (e) {
        console.error(e);
      }
    } else {
      playback.lastTimestamp = null;
    }
  }
  requestAnimationFrame(frame);
}

document.addEventListener("visibilitychange", () => {
  playback.lastTimestamp = null;
});

// ---- Controls ----
animationSelect.addEventListener("change", () => {
  playback.time = 0;
  playback.lastTimestamp = null;
  if (hasModel()) startAnimation(0);
});

btnPlay.addEventListener("click", () => {
  if (!renderer) return;
  if (renderer.animation_finished()) renderer.seek_animation(playback.start);
  renderer.set_animation_playing(!renderer.animation_playing());
  playback.playing = renderer.animation_playing();
  playback.lastTimestamp = null;
  updatePlayButton();
});

inputPlaybackPosition.addEventListener("input", () => {
  playback.time = Number(inputPlaybackPosition.value);
  playback.lastTimestamp = null;
  if (hasModel()) {
    renderer.seek_animation(playback.start + playback.time);
    showElytraAngles();
  }
  updatePlaybackPosition();
});

selectSpeed.addEventListener("change", () => {
  playback.speed = Number(selectSpeed.value);
  if (renderer) renderer.set_animation_speed(playback.speed);
  playback.lastTimestamp = null;
});

inputLoop.addEventListener("change", () => {
  playback.loop = inputLoop.checked;
  if (!hasModel()) return;
  // Changing this keeps the pose, or starts over if the animation had finished.
  const time = renderer.animation_finished() ? 0 : animationTime();
  renderer.set_character_animation_loop(characterId, playback.loop);
  playback.start = renderer.animation_time() - time;
});

/** Play the selected animation from `time` seconds into its cycle. */
function startAnimation(time) {
  renderer.set_character_animation(characterId, animationSelect.value);
  renderer.set_character_animation_loop(characterId, playback.loop);
  playback.start = renderer.animation_time();
  playback.duration = renderer.animation_duration();
  renderer.seek_animation(playback.start + time);
  playback.time = animationTime();
  showElytraAngles();
  updatePlaybackControls();
}

/** The position within the animation's cycle, in seconds. */
function animationTime() {
  const elapsed = renderer.animation_time() - playback.start;
  return playback.loop ? elapsed % playback.duration : Math.min(elapsed, playback.duration);
}

function updatePlaybackControls() {
  inputPlaybackPosition.max = playback.duration;
  selectSpeed.value = String(playback.speed);
  inputLoop.checked = playback.loop;
  updatePlayButton();
  updatePlaybackPosition();
}

function updatePlayButton() {
  btnPlay.innerHTML = playback.playing ? "&#10074;&#10074;" : "&#9654;";
  btnPlay.setAttribute("aria-label", playback.playing ? "Pause Animation" : "Play Animation");
  btnPlay.title = playback.playing ? "Pause Animation" : "Play Animation";
}

function updatePlaybackPosition() {
  inputPlaybackPosition.value = playback.time;
  outputPlaybackPosition.value = `${playback.time.toFixed(2)} / ${playback.duration.toFixed(2)}`;
}

/** Let the elytra controls follow the animation unless they override it. */
function showElytraAngles() {
  if (elytraOverridden || !hasModel()) return;
  inputElytraPitch.value = renderer.elytra_pitch(characterId);
  inputElytraSpread.value = renderer.elytra_spread(characterId);
  updateElytraAngleOutputs();
}

function updateElytraAngleOutputs() {
  const pitch = Number(inputElytraPitch.value);
  const spread = Number(inputElytraSpread.value);
  outputElytraPitch.value = `${pitch}°`;
  outputElytraSpread.value = `${spread}°`;
}

function syncElytraAngles() {
  elytraOverridden = true;
  updateElytraAngleOutputs();
  const pitch = Number(inputElytraPitch.value);
  const spread = Number(inputElytraSpread.value);
  if (hasModel()) renderer.set_character_elytra_angles(characterId, pitch, spread);
}

inputElytraPitch.addEventListener("input", syncElytraAngles);
inputElytraSpread.addEventListener("input", syncElytraAngles);

btnResetElytra.addEventListener("click", () => {
  elytraOverridden = false;
  if (!hasModel()) return;
  renderer.reset_character_elytra_angles(characterId);
  showElytraAngles();
});

skinTypeSelect.addEventListener("change", () => {
  if (skinBytes) renderer.set_character_skin(characterId, skinBytes, skinTypeSelect.value);
});

function syncNametag() {
  if (!hasModel()) return;
  renderer.set_character_nametag(characterId, inputNametag.value, inputNametagSeeThrough.checked);
}

inputNametag.addEventListener("input", syncNametag);
inputNametagSeeThrough.addEventListener("change", syncNametag);

function syncBodyVisibility() {
  if (!hasModel()) return;
  for (const input of bodyPartInputs) {
    const visible = skinBytes !== null && input.checked;
    renderer.set_character_part_visibility(
      characterId,
      input.dataset.bodyPart,
      visible && !inputHideInner.checked,
      visible && !inputHideOuter.checked,
    );
  }
}

inputHideInner.addEventListener("change", syncBodyVisibility);
inputHideOuter.addEventListener("change", syncBodyVisibility);
for (const input of bodyPartInputs) {
  input.addEventListener("change", syncBodyVisibility);
}

// ---- Resolution presets ----
sizePresets.addEventListener("click", (e) => {
  const btn = /** @type {HTMLElement} */ (e.target).closest(".size-preset");
  if (!btn) return;
  const w = parseInt(btn.dataset.w, 10);
  const h = parseInt(btn.dataset.h, 10);
  if (!w || !h) return;
  inputSizeW.value = w;
  inputSizeH.value = h;
  sizePresets.querySelectorAll(".size-preset").forEach(b => b.classList.remove("active"));
  btn.classList.add("active");
});
inputSizeW.addEventListener(
  "input",
  () => sizePresets.querySelectorAll(".size-preset").forEach(b => b.classList.remove("active")),
);
inputSizeH.addEventListener(
  "input",
  () => sizePresets.querySelectorAll(".size-preset").forEach(b => b.classList.remove("active")),
);

// ---- Export format ----
let currentFormat = "png";
const formatLabels = {
  png: "PNG",
  webp: "WebP",
  jpeg: "JPEG",
};

function setExportFormat(format) {
  format = (format || "png").toLowerCase();
  if (!["png", "webp", "jpeg"].includes(format)) return;
  currentFormat = format;

  if (formatPresets) {
    formatPresets.querySelectorAll(".format-preset").forEach(btn => {
      btn.classList.toggle("active", btn.dataset.format === currentFormat);
    });
  }
  if (selectExportFormat && selectExportFormat.value !== currentFormat) {
    selectExportFormat.value = currentFormat;
  }

  const label = formatLabels[currentFormat] || currentFormat.toUpperCase();
  btnExport.title = `Save rendered ${label}`;
  if (btnExportText) {
    btnExportText.textContent = `Export ${label}`;
  } else {
    btnExport.textContent = `Export ${label}`;
  }
}

if (formatPresets) {
  formatPresets.addEventListener("click", (e) => {
    const btn = /** @type {HTMLElement} */ (e.target).closest(".format-preset");
    if (!btn || !btn.dataset.format) return;
    setExportFormat(btn.dataset.format);
  });
}

if (selectExportFormat) {
  selectExportFormat.addEventListener("change", () => {
    setExportFormat(selectExportFormat.value);
  });
}

inputBgCustom.addEventListener("input", () => {
  setActivePreset(null);
  clearBackgroundImage();
  syncBackground();
});
inputBgAlpha.addEventListener("input", () => {
  clearBackgroundImage();
  syncBackground();
});

bgPresets.addEventListener("click", (e) => {
  const btn = /** @type {HTMLElement} */ (e.target).closest(".bg-swatch");
  if (!btn || btn.classList.contains("custom")) return;
  const hex = btn.dataset.color;
  const alpha = btn.dataset.alpha;
  if (hex == null) return;
  setActivePreset(btn);
  inputBgCustom.value = hex;
  inputBgAlpha.value = alpha || "100";
  clearBackgroundImage();
  syncBackground();
});

function setActivePreset(el) {
  bgPresets.querySelectorAll(".bg-swatch").forEach(b => b.classList.remove("active"));
  inputBgCustom.classList.remove("active");
  if (el) el.classList.add("active");
}

function syncBackground() {
  if (!renderer) return;
  const hex = inputBgCustom.value;
  const r = parseInt(hex.slice(1, 3), 16) / 255;
  const g = parseInt(hex.slice(3, 5), 16) / 255;
  const b = parseInt(hex.slice(5, 7), 16) / 255;
  const a = parseInt(inputBgAlpha.value, 10) / 100;
  bg.r = r;
  bg.g = g;
  bg.b = b;
  bg.a = a;
  // Canvas may be opaque — composite against page background for preview.
  if (a < 0.01) {
    renderer.set_background(0.98, 0.98, 0.98, 1.0); // #fafafa
  } else if (a < 1.0) {
    const fa = [0.98, 0.98, 0.98]; // page bg
    renderer.set_background(
      r * a + fa[0] * (1 - a),
      g * a + fa[1] * (1 - a),
      b * a + fa[2] * (1 - a),
      1.0,
    );
  } else {
    renderer.set_background(r, g, b, 1.0);
  }
}

// ---- Background image / panorama ----

/** Remove the background image/panorama and reset the related UI state. */
function clearBackgroundImage() {
  if (renderer) renderer.clear_background();
  inputBgImage.value = "";
  inputBgPanorama.value = "";
  bgStatus.textContent = "";
  btnBgClear.disabled = true;
  selectBgFit.disabled = true;
}

async function readFileBytes(file) {
  const buffer = await file.arrayBuffer();
  return new Uint8Array(buffer);
}

function showBackgroundStatus(kind, name) {
  const text = `${kind}: ${name}`;
  bgStatus.textContent = text;
  btnBgClear.disabled = false;
}

async function setBackgroundImageFromFile(file) {
  if (!renderer) return;
  try {
    renderer.set_background_image(await readFileBytes(file));
    selectBgFit.disabled = false;
    showBackgroundStatus("Background image", file.name);
  } catch (err) {
    console.error("Failed to load background image:", err);
    bgStatus.textContent = `Failed to load background image: ${file.name}`;
  }
}

async function setPanoramaFromFile(file) {
  if (!renderer) return;
  try {
    renderer.set_panorama(await readFileBytes(file));
    selectBgFit.disabled = true;
    showBackgroundStatus("Panorama", file.name);
  } catch (err) {
    console.error("Failed to load panorama:", err);
    bgStatus.textContent = `Failed to load panorama: ${file.name}`;
  }
}

inputBgImage.addEventListener("change", () => {
  const file = inputBgImage.files?.[0];
  if (file) setBackgroundImageFromFile(file);
});

inputBgPanorama.addEventListener("change", () => {
  const file = inputBgPanorama.files?.[0];
  if (file) setPanoramaFromFile(file);
});

btnBgClear.addEventListener("click", () => {
  clearBackgroundImage();
});

selectBgFit.addEventListener("change", () => {
  if (!renderer) return;
  renderer.set_background_fit(selectBgFit.value);
});

// Build "<span>name</span> <span class=file-tag ...>tag</span>" without
// innerHTML so user-controlled file names can never inject markup (DOM XSS).
function setFileLabel(el, name, tagText, tagClass) {
  el.replaceChildren();
  const nameSpan = document.createElement("span");
  nameSpan.textContent = name;
  el.appendChild(nameSpan);
  if (tagText && tagClass) {
    el.appendChild(document.createTextNode(" "));
    const tagSpan = document.createElement("span");
    tagSpan.className = `file-tag ${tagClass}`;
    tagSpan.textContent = tagText;
    el.appendChild(tagSpan);
  }
}

// ---- File picker ----
fileInput.addEventListener("change", () => {
  const file = fileInput.files?.[0];
  if (!file) return;

  if (!renderer) {
    showError(
      "Renderer not ready",
      "Renderer is not initialized. Please ensure your browser supports WebGPU or WebGL2.",
    );
    return;
  }

  fileName.textContent = file.name;
  console.log("loading:", file.name);

  const reader = new FileReader();
  reader.onload = () => {
    if (!renderer) return;
    const bytes = new Uint8Array(/** @type {ArrayBuffer} */ (reader.result));

    let detectedKind = "skin_double_layer";
    try {
      const rep = inspect_texture(bytes);
      detectedKind = rep.kind;
      console.log("Skin inspection report:", {
        kind: rep.kind,
        dimensions: `${rep.width}x${rep.height}`,
        is_hd: rep.is_hd,
        can_auto_upgrade: rep.can_auto_upgrade,
        desc: rep.description,
      });

      // Mis-upload redirect: if user uploaded a cape/elytra into Skin picker,
      // route it directly to accessory!
      if (rep.kind === "cape" || rep.kind === "elytra") {
        fileInput.value = "";
        fileName.textContent = "";
        accessoryFileName.textContent = "";
        setFileLabel(
          accessoryFileName,
          file.name,
          rep.kind === "elytra" ? "Elytra" : "Cape",
          "badge-cape",
        );
        selectAccessoryMode.value = rep.kind === "elytra" ? "elytra" : "cape";
        applyAccessory(bytes);
        return;
      }

      // Format tag decoration
      const tagText = rep.can_auto_upgrade
        ? "Legacy 64x32 (Auto 2x)"
        : (rep.is_hd ? `HD (${rep.hd_scale}x)` : "Standard");
      const tagClass = rep.can_auto_upgrade ? "badge-warn" : "badge-skin";
      setFileLabel(fileName, file.name, tagText, tagClass);
    } catch (e) {
      console.debug("Texture inspection failed:", e);
      fileName.textContent = file.name;
    }

    dressCharacter(bytes, accessoryBytes);
    cameraViewSelect.value = "perspective";
    customOrbit = null;
    camera.yaw = 180;
    camera.pitch = 90;
    camera.scale = framedScale;
    applyCameraView();
    btnClearSkin?.classList.remove("hidden");
  };
  reader.onerror = () => {
    fileName.textContent = "";
    showError(`Failed to read ${file.name}.`, reader.error?.message);
  };
  reader.readAsArrayBuffer(file);
});

btnClearSkin?.addEventListener("click", () => {
  if (!renderer) return;
  dressCharacter(null, accessoryBytes);
  fileInput.value = "";
  fileName.textContent = "";
  btnClearSkin.classList.add("hidden");
});

function applyAccessory(bytes) {
  if (!renderer) return;
  dressCharacter(skinBytes, bytes);
  btnUploadAccessory.classList.add("hidden");
  accessoryModeWrap.classList.remove("hidden");
}

accessoryInput.addEventListener("change", () => {
  const file = accessoryInput.files?.[0];
  if (!file) return;

  accessoryFileName.textContent = file.name;
  console.log("loading accessory texture:", file.name);

  const reader = new FileReader();
  reader.onload = () => {
    try {
      const bytes = new Uint8Array(/** @type {ArrayBuffer} */ (reader.result));
      // Try to auto-detect mode if inspector is available
      try {
        const report = inspect_texture(bytes);
        console.log("Accessory inspection report:", {
          kind: report.kind,
          dimensions: `${report.width}x${report.height}`,
          is_hd: report.is_hd,
          desc: report.description,
        });

        const kindLabel = report.kind === "elytra" ? "Elytra" : "Cape";
        const tagText = report.is_hd ? `${kindLabel} (${report.hd_scale}x HD)` : kindLabel;
        setFileLabel(accessoryFileName, file.name, tagText, "badge-cape");

        if (report.kind === "elytra") {
          selectAccessoryMode.value = "elytra";
        } else if (report.kind === "cape") {
          selectAccessoryMode.value = "cape";
        }
      } catch (err) {
        console.debug("Texture inspection skipped:", err);
        accessoryFileName.textContent = file.name;
      }
      applyAccessory(bytes);
    } catch (e) {
      console.error("Failed to apply accessory:", e);
      clearAccessory();
    }
  };
  reader.onerror = () => {
    console.error(`Failed to read ${file.name}.`, reader.error?.message);
    clearAccessory();
  };
  reader.readAsArrayBuffer(file);
});

selectAccessoryMode.addEventListener("change", () => {
  if (accessoryBytes) {
    applyAccessory(accessoryBytes);
  }
});

function clearAccessory() {
  accessoryInput.value = "";
  accessoryFileName.textContent = "";
  btnUploadAccessory.classList.remove("hidden");
  accessoryModeWrap.classList.add("hidden");
  if (renderer) dressCharacter(skinBytes, null);
}

btnClearAccessory.addEventListener("click", clearAccessory);

function syncCamera() {
  renderer.set_camera(camera.yaw, camera.pitch, camera.scale);
}

/**
 * Apply the selected view to the current orbit and zoom. Without a character this waits until one
 * is added, because the renderer stops framing new characters once a camera has been chosen.
 */
function applyCameraView() {
  if (!hasModel()) return;
  if (cameraViewSelect.value === "perspective") {
    renderer.set_perspective_view();
  } else if (cameraViewSelect.value === "custom") {
    if (customOrbit) [camera.yaw, camera.pitch] = customOrbit;
    renderer.set_orthographic_view();
  } else {
    renderer.set_view_preset(cameraViewSelect.value);
    [camera.yaw, camera.pitch] = renderer.camera_angles();
  }
  syncCamera();
}

cameraViewSelect.addEventListener("change", applyCameraView);

// ---- Interaction: left drag orbits, right drag or Shift+left drag pans, scroll zooms ----
let dragging = false;
let panning = false;
let dragLast = { x: 0, y: 0 };
/** Window-level context menu suppression, held a little after the drag for Windows. */
let suppressMenuTimer = null;

function suppressContextMenu(e) {
  e.preventDefault();
}

canvas.addEventListener("mousedown", (e) => {
  if (!hasModel()) return;
  dragging = true;
  // The gesture is decided on press: dragging mid-press with the other button or
  // toggling Shift does not switch between orbit and pan.
  panning = e.button === 2 || e.shiftKey;
  dragLast = { x: e.clientX, y: e.clientY };
  canvas.style.cursor = panning ? "move" : "grabbing";
  if (panning) {
    // Windows fires `contextmenu` on mouseup, possibly outside the canvas; keep the
    // page menu suppressed until shortly after the drag ends.
    clearTimeout(suppressMenuTimer);
    suppressMenuTimer = null;
    window.addEventListener("contextmenu", suppressContextMenu, { capture: true });
  }
});

window.addEventListener("mousemove", (e) => {
  if (!dragging || !hasModel()) return;
  const dx = e.clientX - dragLast.x;
  const dy = e.clientY - dragLast.y;
  dragLast = { x: e.clientX, y: e.clientY };
  if (panning) {
    renderer.pan_character(characterId, dx, dy, canvas.clientHeight);
    return;
  }
  camera.yaw = (camera.yaw - dx * 0.5) % 360;
  if (camera.yaw < 0) camera.yaw += 360;
  camera.pitch = Math.min(180, Math.max(0, camera.pitch + dy * 0.5));
  if ((dx || dy) && cameraViewSelect.value !== "perspective") {
    customOrbit = [camera.yaw, camera.pitch];
    cameraViewSelect.value = "custom";
  }
  syncCamera();
});

window.addEventListener("mouseup", () => {
  dragging = false;
  panning = false;
  if (hasModel()) canvas.style.cursor = "grab";
  if (suppressMenuTimer == null) {
    suppressMenuTimer = setTimeout(() => {
      window.removeEventListener("contextmenu", suppressContextMenu, { capture: true });
      suppressMenuTimer = null;
    }, 250);
  }
});

canvas.addEventListener("contextmenu", (e) => e.preventDefault());

canvas.addEventListener("dblclick", () => {
  if (!renderer || !hasModel()) return;
  renderer.reset_character_position(characterId);
});

canvas.addEventListener("wheel", (e) => {
  if (!hasModel()) return;
  e.preventDefault();
  camera.scale = Math.min(4.0, Math.max(0.25, camera.scale - e.deltaY * 0.005));
  syncCamera();
}, { passive: false });

// ---- Copy to Clipboard ----
btnCopy.addEventListener("click", async () => {
  if (!renderer || !hasModel()) return;
  btnCopy.disabled = true;
  btnCopy.textContent = "Copying…";
  try {
    const w = Math.max(64, Math.min(4096, parseInt(inputSizeW.value, 10) || 800));
    const h = Math.max(64, Math.min(4096, parseInt(inputSizeH.value, 10) || 600));
    renderer.set_background(bg.r, bg.g, bg.b, bg.a);
    window.__eidolon_suspend_raf = true;
    const pngBytes = await renderer.capture_frame(w, h, "png");
    syncBackground();
    const blob = new Blob([pngBytes], { type: "image/png" });

    if (!navigator.clipboard?.write) {
      throw new Error("Async Clipboard API not supported or context insecure");
    }

    await navigator.clipboard.write([
      new ClipboardItem({ "image/png": blob }),
    ]);
    btnCopy.textContent = "Copied!";
    setTimeout(() => {
      btnCopy.textContent = "Copy to Clipboard";
    }, 2000);
  } catch (e) {
    console.error("Copy to clipboard failed:", e);
    btnCopy.textContent = "Failed";
    setTimeout(() => {
      btnCopy.textContent = "Copy to Clipboard";
    }, 2000);
  } finally {
    window.__eidolon_suspend_raf = false;
    btnCopy.disabled = false;
  }
});

// ---- Export ----
btnExport.addEventListener("click", async () => {
  if (!renderer || !hasModel()) return;
  btnExport.disabled = true;
  if (btnExportText) {
    btnExportText.textContent = "Exporting…";
  } else {
    btnExport.textContent = "Exporting…";
  }
  try {
    const w = Math.max(64, Math.min(4096, parseInt(inputSizeW.value, 10) || 800));
    const h = Math.max(64, Math.min(4096, parseInt(inputSizeH.value, 10) || 600));
    // Set true RGBA for export (supports transparency), then restore preview color.
    renderer.set_background(bg.r, bg.g, bg.b, bg.a);
    window.__eidolon_suspend_raf = true;
    const bytes = await renderer.capture_frame(w, h, currentFormat);
    syncBackground(); // restore preview-adapted color

    const mimeMap = {
      png: "image/png",
      webp: "image/webp",
      jpeg: "image/jpeg",
    };
    const extMap = {
      png: "png",
      webp: "webp",
      jpeg: "jpg",
    };
    const descMap = {
      png: "PNG Image",
      webp: "WebP Image",
      jpeg: "JPEG Image",
    };

    const mime = mimeMap[currentFormat] || "image/png";
    const ext = extMap[currentFormat] || "png";
    const desc = descMap[currentFormat] || "Image";
    const fileName = `rendered_skin.${ext}`;

    const blob = new Blob([bytes], { type: mime });
    if (window.showSaveFilePicker) {
      try {
        const handle = await window.showSaveFilePicker({
          suggestedName: fileName,
          types: [{ description: desc, accept: { [mime]: [`.${ext}`] } }],
        });
        const writable = await handle.createWritable();
        await writable.write(blob);
        await writable.close();
      } catch (e) {
        if (e.name !== "AbortError") console.error("Export failed:", e);
      }
    } else {
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = fileName;
      a.click();
      URL.revokeObjectURL(url);
    }
    console.log("exported:", bytes.length, "bytes");
  } catch (e) {
    console.error("Export failed:", e);
  } finally {
    window.__eidolon_suspend_raf = false;
    btnExport.disabled = false;
    setExportFormat(currentFormat);
  }
});

// ---- Helpers ----
// Build the error empty-state via DOM APIs so user-controlled strings
// (e.g. file names passed as title/detail) render as plain text.
function showError(title, detail) {
  resultDiv.replaceChildren();

  const state = document.createElement("div");
  state.className = "empty-state";

  const icon = document.createElement("div");
  icon.className = "icon";
  const svgNS = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(svgNS, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("fill", "none");
  svg.setAttribute("stroke", "currentColor");
  svg.setAttribute("stroke-width", "1.5");
  svg.setAttribute("stroke-linecap", "round");
  const circle = document.createElementNS(svgNS, "circle");
  circle.setAttribute("cx", "12");
  circle.setAttribute("cy", "12");
  circle.setAttribute("r", "10");
  const line1 = document.createElementNS(svgNS, "line");
  line1.setAttribute("x1", "12");
  line1.setAttribute("y1", "8");
  line1.setAttribute("x2", "12");
  line1.setAttribute("y2", "12");
  const line2 = document.createElementNS(svgNS, "line");
  line2.setAttribute("x1", "12");
  line2.setAttribute("y1", "16");
  line2.setAttribute("x2", "12.01");
  line2.setAttribute("y2", "16");
  svg.append(circle, line1, line2);
  icon.appendChild(svg);

  const h2 = document.createElement("h2");
  h2.textContent = title;

  const p = document.createElement("p");
  p.textContent = detail || "Try a different skin file.";

  state.append(icon, h2, p);
  resultDiv.appendChild(state);
}

updatePlayButton();
boot();
