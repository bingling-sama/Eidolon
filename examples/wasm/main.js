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

import { CanvasRenderer, inspectTexture } from "./pkg/eidolon.js";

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
    renderer.clearCharacters();
    characterId = null;
  } else {
    const body = skin ?? blankSkin();
    const isNew = characterId === null;
    const id = isNew ? renderer.addCharacter(body, skinTypeSelect.value) : characterId;
    try {
      if (!isNew) renderer.setCharacterSkin(id, body, skinTypeSelect.value);
      if (!accessory) {
        renderer.clearCharacterCape(id);
      } else if (selectAccessoryMode.value === "elytra") {
        renderer.setCharacterElytra(id, accessory);
      } else {
        renderer.setCharacterCape(id, accessory);
      }
    } catch (e) {
      if (isNew) renderer.removeCharacter(id);
      throw e;
    }
    characterId = id;
    if (isNew) {
      applyCameraView();
      startAnimation(0);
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

const reduceMotion = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
/** The renderer clock position at which the current animation began (UI cycle offset). */
let playbackStart = 0;
/** The remembered custom orthographic orbit, read from the renderer after a drag. */
let customAngles = null;
/** rAF bookkeeping for frame deltas. */
let lastTimestamp = null;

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
    renderer.setAnimationSpeed(Number(selectSpeed.value));
    renderer.setAnimationPlaying(!reduceMotion);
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
      const wasPlaying = renderer.animationPlaying();
      if (lastTimestamp != null) {
        const deltaSeconds = Math.max(0, (timestamp - lastTimestamp) / 1000);
        try {
          renderer.advanceAnimation(deltaSeconds);
        } catch (e) {
          console.error("Animation advance failed:", e);
        }
      }
      lastTimestamp = timestamp;
      if (renderer.animationFinished()) renderer.setAnimationPlaying(false);
      if (renderer.animationPlaying() !== wasPlaying) updatePlayButton();
      showElytraAngles();
      updatePlaybackPosition();

      try {
        renderer.renderFrame();
      } catch (e) {
        console.error(e);
      }
    } else {
      lastTimestamp = null;
    }
  }
  requestAnimationFrame(frame);
}

document.addEventListener("visibilitychange", () => {
  lastTimestamp = null;
});

// ---- Controls ----
animationSelect.addEventListener("change", () => {
  lastTimestamp = null;
  if (hasModel()) startAnimation(0);
});

btnPlay.addEventListener("click", () => {
  if (!renderer) return;
  if (renderer.animationFinished()) renderer.seekAnimation(playbackStart);
  renderer.setAnimationPlaying(!renderer.animationPlaying());
  lastTimestamp = null;
  updatePlayButton();
});

inputPlaybackPosition.addEventListener("input", () => {
  lastTimestamp = null;
  if (hasModel()) {
    renderer.seekAnimation(playbackStart + Number(inputPlaybackPosition.value));
    showElytraAngles();
  }
  updatePlaybackPosition();
});

selectSpeed.addEventListener("change", () => {
  renderer.setAnimationSpeed(Number(selectSpeed.value));
  lastTimestamp = null;
});

inputLoop.addEventListener("change", () => {
  if (!hasModel()) return;
  // Changing this keeps the pose, or starts over if the animation had finished.
  const time = renderer.animationFinished() ? 0 : animationTime();
  renderer.setCharacterAnimationLoop(characterId, inputLoop.checked);
  playbackStart = renderer.animationTime() - time;
});

/** Play the selected animation from `time` seconds into its cycle. */
function startAnimation(time) {
  renderer.setCharacterAnimation(characterId, animationSelect.value);
  renderer.setCharacterAnimationLoop(characterId, inputLoop.checked);
  playbackStart = renderer.animationTime();
  renderer.seekAnimation(playbackStart + time);
  showElytraAngles();
  updatePlaybackControls();
}

/** The position within the animation's cycle, in seconds. */
function animationTime() {
  const elapsed = renderer.animationTime() - playbackStart;
  const duration = renderer.animationDuration();
  const looping = hasModel() && renderer.loopMode(characterId) === "loop";
  return looping ? elapsed % duration : Math.min(elapsed, duration);
}

function updatePlaybackControls() {
  inputPlaybackPosition.max = renderer.animationDuration();
  updatePlayButton();
  updatePlaybackPosition();
}

function updatePlayButton() {
  if (!renderer) return;
  const playing = renderer.animationPlaying();
  btnPlay.innerHTML = playing ? "&#10074;&#10074;" : "&#9654;";
  btnPlay.setAttribute("aria-label", playing ? "Pause Animation" : "Play Animation");
  btnPlay.title = playing ? "Pause Animation" : "Play Animation";
}

function updatePlaybackPosition() {
  const time = animationTime();
  const duration = renderer.animationDuration();
  inputPlaybackPosition.value = time;
  outputPlaybackPosition.value = `${time.toFixed(2)} / ${duration.toFixed(2)}`;
}

/** Let the elytra controls follow the animation unless they override it. */
function showElytraAngles() {
  if (elytraOverridden || !hasModel()) return;
  inputElytraPitch.value = renderer.elytraPitch(characterId);
  inputElytraSpread.value = renderer.elytraSpread(characterId);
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
  if (hasModel()) renderer.setCharacterElytraAngles(characterId, pitch, spread);
}

inputElytraPitch.addEventListener("input", syncElytraAngles);
inputElytraSpread.addEventListener("input", syncElytraAngles);

btnResetElytra.addEventListener("click", () => {
  elytraOverridden = false;
  if (!hasModel()) return;
  renderer.resetCharacterElytraAngles(characterId);
  showElytraAngles();
});

skinTypeSelect.addEventListener("change", () => {
  if (skinBytes) renderer.setCharacterSkin(characterId, skinBytes, skinTypeSelect.value);
});

function syncNametag() {
  if (!hasModel()) return;
  renderer.setCharacterNametag(characterId, inputNametag.value, inputNametagSeeThrough.checked);
}

inputNametag.addEventListener("input", syncNametag);
inputNametagSeeThrough.addEventListener("change", syncNametag);

function syncBodyVisibility() {
  if (!hasModel()) return;
  for (const input of bodyPartInputs) {
    const visible = skinBytes !== null && input.checked;
    renderer.setCharacterPartVisibility(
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

/** The user's chosen background color, parsed from the color/alpha controls. */
function backgroundColor() {
  const hex = inputBgCustom.value;
  const r = parseInt(hex.slice(1, 3), 16) / 255;
  const g = parseInt(hex.slice(3, 5), 16) / 255;
  const b = parseInt(hex.slice(5, 7), 16) / 255;
  const a = parseInt(inputBgAlpha.value, 10) / 100;
  return { r, g, b, a };
}

function syncBackground() {
  if (!renderer) return;
  const { r, g, b, a } = backgroundColor();
  // Canvas may be opaque — composite against page background for preview.
  if (a < 0.01) {
    renderer.setBackground(0.98, 0.98, 0.98, 1.0); // #fafafa
  } else if (a < 1.0) {
    const fa = [0.98, 0.98, 0.98]; // page bg
    renderer.setBackground(
      r * a + fa[0] * (1 - a),
      g * a + fa[1] * (1 - a),
      b * a + fa[2] * (1 - a),
      1.0,
    );
  } else {
    renderer.setBackground(r, g, b, 1.0);
  }
}

// ---- Background image / panorama ----

/** Remove the background image/panorama and reset the related UI state. */
function clearBackgroundImage() {
  if (renderer) renderer.clearBackground();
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
    renderer.setBackgroundImage(await readFileBytes(file));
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
    renderer.setPanorama(await readFileBytes(file));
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
  renderer.setBackgroundFit(selectBgFit.value);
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
      const rep = inspectTexture(bytes);
      detectedKind = rep.kind;
      console.log("Skin inspection report:", {
        kind: rep.kind,
        dimensions: `${rep.width}x${rep.height}`,
        isHd: rep.isHd,
        canAutoUpgrade: rep.canAutoUpgrade,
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
      const tagText = rep.canAutoUpgrade
        ? "Legacy 64x32 (Auto 2x)"
        : (rep.isHd ? `HD (${rep.hdScale}x)` : "Standard");
      const tagClass = rep.canAutoUpgrade ? "badge-warn" : "badge-skin";
      setFileLabel(fileName, file.name, tagText, tagClass);
    } catch (e) {
      console.debug("Texture inspection failed:", e);
      fileName.textContent = file.name;
    }

    dressCharacter(bytes, accessoryBytes);
    // Reset the camera to a front, framed view (the renderer re-frames and the view is chosen).
    cameraViewSelect.value = "perspective";
    customAngles = null;
    renderer.frameCamera();
    renderer.setCamera(180, 90, renderer.cameraScale());
    renderer.setPerspectiveView();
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
        const report = inspectTexture(bytes);
        console.log("Accessory inspection report:", {
          kind: report.kind,
          dimensions: `${report.width}x${report.height}`,
          isHd: report.isHd,
          desc: report.description,
        });

        const kindLabel = report.kind === "elytra" ? "Elytra" : "Cape";
        const tagText = report.isHd ? `${kindLabel} (${report.hdScale}x HD)` : kindLabel;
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

/**
 * Apply the selected view to the current orbit and zoom. Without a character this waits until one
 * is added, because the renderer stops framing new characters once a camera has been chosen.
 */
function applyCameraView() {
  if (!hasModel()) return;
  if (cameraViewSelect.value === "perspective") {
    renderer.setPerspectiveView();
  } else if (cameraViewSelect.value === "custom") {
    if (customAngles) renderer.setCamera(customAngles[0], customAngles[1], renderer.cameraScale());
    renderer.setOrthographicView();
  } else {
    renderer.setViewPreset(cameraViewSelect.value);
  }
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
    renderer.panCharacter(characterId, dx, dy, canvas.clientHeight);
    return;
  }
  renderer.orbit(dx, dy);
  if ((dx || dy) && cameraViewSelect.value !== "perspective") {
    customAngles = renderer.cameraAngles();
    cameraViewSelect.value = "custom";
  }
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
  renderer.resetCharacterPosition(characterId);
});

canvas.addEventListener("wheel", (e) => {
  if (!hasModel()) return;
  e.preventDefault();
  const scale = renderer.cameraScale();
  const next = Math.min(4.0, Math.max(0.25, scale - e.deltaY * 0.005));
  renderer.zoom(next / scale);
}, { passive: false });

// ---- Copy to Clipboard ----
btnCopy.addEventListener("click", async () => {
  if (!renderer || !hasModel()) return;
  btnCopy.disabled = true;
  btnCopy.textContent = "Copying…";
  try {
    const w = Math.max(64, Math.min(4096, parseInt(inputSizeW.value, 10) || 800));
    const h = Math.max(64, Math.min(4096, parseInt(inputSizeH.value, 10) || 600));
    const { r, g, b, a } = backgroundColor();
    renderer.setBackground(r, g, b, a);
    window.__eidolon_suspend_raf = true;
    const pngBytes = await renderer.captureFrame(w, h, "png");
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
    const { r, g, b, a } = backgroundColor();
    renderer.setBackground(r, g, b, a);
    window.__eidolon_suspend_raf = true;
    const bytes = await renderer.captureFrame(w, h, currentFormat);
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
