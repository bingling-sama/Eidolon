import { expect, test } from "@playwright/test";
import { readFileSync } from "node:fs";

const skin = readFileSync(new URL("../../../resources/bingling_sama.png", import.meta.url));
const cape = readFileSync(new URL("../../../resources/Turtle_Cape.png", import.meta.url));
const background = readFileSync(new URL("../../../resources/SSSSSteven.png", import.meta.url));
const pngFilePayload = (name, buffer = skin) => ({ name, mimeType: "image/png", buffer });

async function openStudio(page) {
  await page.goto("/");
  await expect(page.locator("#result")).toHaveAttribute("data-renderer-ready", "true");
}

async function loadSkin(page) {
  await page.locator("#file-input").setInputFiles(pngFilePayload("skin.png"));
  await expect(page.locator("#btn-export")).toBeEnabled();
}

test("the skin picker stays disabled until Studio is ready", async ({ page }) => {
  const { promise: start, resolve: resume } = Promise.withResolvers();
  await page.route("**/main.js*", async (route) => {
    await start;
    await route.continue();
  });
  await page.goto("/", { waitUntil: "commit" });
  const picker = page.locator("#file-input");
  await expect(picker).toBeDisabled();
  resume();
  await expect(page.locator("#result")).toHaveAttribute("data-renderer-ready", "true");
  await expect(picker).toBeEnabled();
});

async function recordSaves(page) {
  await page.evaluate(() => {
    window.saved = [];
    window.showSaveFilePicker = async ({ suggestedName, types }) => ({
      createWritable: async () => ({
        write: async (blob) => {
          window.saved.push({ suggestedName, blob, options: types[0] });
        },
        close: async () => {},
      }),
    });
  });
}

test("an export keeps its original encoder, name and MIME while the next format changes", async ({ page }) => {
  await openStudio(page);
  await loadSkin(page);
  await recordSaves(page);
  await page.evaluate(() => {
    const renderer = window.__eidolon_renderer;
    const capture = renderer.captureFrame.bind(renderer);
    const gate = new Promise(resolve => window.resumeCapture = resolve);
    renderer.captureFrame = async (...args) => {
      await gate;
      return capture(...args);
    };
  });
  await page.locator("#btn-export").click();
  await expect(page.locator("#btn-export")).toBeDisabled();
  await expect(page.locator("#btn-copy")).toBeEnabled();
  await page.locator(".format-preset[data-format=\"jpeg\"]").click();
  await page.evaluate(() => window.resumeCapture());
  await expect(page.locator("#btn-export")).toBeEnabled();
  await page.locator("#btn-export").click();
  await expect(page.locator("#btn-export")).toBeEnabled();
  const saved = await page.evaluate(() =>
    Promise.all(window.saved.map(async ({ suggestedName, blob, options }) => {
      const header = [...new Uint8Array(await blob.slice(0, 3).arrayBuffer())];
      return [suggestedName, blob.type, header, options];
    }))
  );
  expect(saved).toEqual([
    ["rendered_skin.png", "image/png", [137, 80, 78], {
      description: "PNG Image",
      accept: { "image/png": [".png"] },
    }],
    ["rendered_skin.jpg", "image/jpeg", [255, 216, 255], {
      description: "JPEG Image",
      accept: { "image/jpeg": [".jpg"] },
    }],
  ]);
});

async function recordBackground(page) {
  await page.evaluate(() => {
    const renderer = window.__eidolon_renderer;
    const set = renderer.setBackground.bind(renderer);
    window.colors = [];
    renderer.setBackground = (...rgba) => {
      window.colors.push(rgba);
      set(...rgba);
    };
  });
}

test("overlapping copy and export keep their own background even if the first capture fails", async ({ page }) => {
  await openStudio(page);
  await loadSkin(page);
  const copy = page.locator("#btn-copy");
  const save = page.locator("#btn-export");
  const transparent = page.locator(".bg-swatch.transparent");
  await transparent.click();
  await recordSaves(page);
  await recordBackground(page);
  await page.evaluate(() => {
    const renderer = window.__eidolon_renderer;
    const capture = renderer.captureFrame.bind(renderer);
    const gate = new Promise(resolve => window.finishCopy = resolve);
    renderer.captureFrame = async () => {
      renderer.captureFrame = capture;
      await gate;
      window.copyColor = window.colors.at(-1);
      throw new Error("copy failed");
    };
  });
  await copy.click();
  await expect(copy).toBeDisabled();
  await expect(save).toBeEnabled();
  await page.locator(".bg-swatch[title=\"White\"]").click();
  await save.click();
  await transparent.click();
  await page.evaluate(() => window.finishCopy());
  await expect(copy).toBeEnabled();
  await expect(save).toBeEnabled();
  expect(await page.evaluate(() => window.copyColor)).toEqual([0, 0, 0, 0]);
  const corner = await page.evaluate(async () => {
    const image = await createImageBitmap(window.saved[0].blob);
    const context = document.createElement("canvas").getContext("2d");
    context.drawImage(image, 0, 0);
    image.close();
    return [...context.getImageData(0, 0, 1, 1).data];
  });
  expect(corner).toEqual([255, 255, 255, 255]);
  expect(await page.evaluate(() => window.colors.at(-1))).toEqual([0.98, 0.98, 0.98, 1]);
});

test("failed copies and exports restore the preview color, animation and controls", async ({ page }) => {
  await openStudio(page);
  await loadSkin(page);
  await recordBackground(page);
  await page.evaluate(() => {
    window.__eidolon_renderer.captureFrame = async () => {
      throw new Error("capture failed");
    };
  });
  for (const id of ["btn-copy", "btn-export"]) {
    await page.locator("#" + id).click();
    await expect(page.locator("#btn-export")).toBeEnabled();
    await expect(page.locator("#btn-copy")).toBeEnabled();
    await expect(page.locator("#btn-copy svg")).toHaveCount(1);
    const state = await page.evaluate(() => ({
      colors: window.colors.splice(0),
      time: window.__eidolon_renderer.animationTime(),
    }));
    expect(state.colors[0][3]).toBe(0);
    expect(state.colors.at(-1)).toEqual([0.98, 0.98, 0.98, 1]);
    await expect.poll(() => page.evaluate(() => window.__eidolon_renderer.animationTime()))
      .toBeGreaterThan(state.time);
  }
});

test("a rejected skin keeps the canvas and last successful skin through retries", async ({ page }) => {
  await openStudio(page);
  await page.evaluate(() => {
    const read = FileReader.prototype.readAsArrayBuffer;
    FileReader.prototype.readAsArrayBuffer = function(file) {
      if (file.name === "unreadable.png") {
        queueMicrotask(() => this.dispatchEvent(new ProgressEvent("error")));
      } else {
        read.call(this, file);
      }
    };
    window.initialCanvas = document.querySelector("#result canvas");
  });
  const picker = page.locator("#file-input");
  const error = page.locator("#skin-error");
  const label = page.locator("#file-name");
  const key = () =>
    page.evaluate(() => JSON.parse(window.__eidolon_renderer.toSceneSpec()).characters[0].texture);
  await picker.setInputFiles(pngFilePayload("unreadable.png"));
  await expect(error).toContainText("unreadable.png");
  await expect(page.locator("#btn-export")).toBeDisabled();
  await expect(page.locator("#result-hint")).toBeVisible();
  await loadSkin(page);
  await expect(error).toBeEmpty();
  const original = await key();
  for (const file of [
    pngFilePayload("unreadable.png"),
    pngFilePayload("retry.png", Buffer.from("invalid")),
  ]) {
    await picker.setInputFiles(file);
    await expect(error).toContainText(file.name);
    await expect(picker).toHaveValue("");
    await expect(label).toContainText("skin.png");
    await expect(page.locator("#btn-export")).toBeEnabled();
    expect(await key()).toBe(original);
  }
  await picker.setInputFiles(pngFilePayload("retry.png"));
  await expect(label).toContainText("retry.png");
  await expect(picker).toHaveValue(/retry\.png$/);
  await expect(error).toBeEmpty();
  await expect(page.locator("#result canvas")).toHaveCount(1);
  await expect(page.locator("#result canvas")).toBeVisible();
  expect(
    await page.evaluate(() => document.querySelector("#result canvas") === window.initialCanvas),
  ).toBe(true);
  expect(await key()).not.toBe(original);
  await expect(page.locator("#btn-export")).toBeEnabled();
});

test("changing a skin or cape preserves the other texture", async ({ page }) => {
  await openStudio(page);
  const picker = page.locator("#file-input");
  const character = () =>
    page.evaluate(() => JSON.parse(window.__eidolon_renderer.toSceneSpec()).characters[0]);
  await loadSkin(page);
  const original = await character();
  await page.locator("#select-accessory-mode").evaluate(select => select.value = "elytra");
  await picker.setInputFiles(pngFilePayload("cape.png", cape));
  await expect(page.locator("#accessory-file-name")).toContainText("cape.png");
  await expect(page.locator("#select-accessory-mode")).toHaveValue("cape");
  const equipped = await character();
  expect(equipped.texture).toBe(original.texture);
  expect(equipped.backEquipment.kind).toBe("cape");

  await picker.setInputFiles(pngFilePayload("replacement.png"));
  await expect(page.locator("#file-name")).toContainText("replacement.png");
  const changed = await character();
  expect(changed.texture).not.toBe(original.texture);
  expect(changed.backEquipment).toEqual(equipped.backEquipment);
});

test("pending image reads cannot undo clear or overwrite a newer panorama", async ({ page }) => {
  await openStudio(page);
  const image = page.locator("#input-bg-image");
  const panorama = page.locator("#input-bg-panorama");
  const clear = page.locator("#btn-bg-clear");
  const fit = page.locator("#select-bg-fit");
  const status = page.locator("#bg-status");
  const current = () =>
    page.evaluate(() => JSON.parse(window.__eidolon_renderer.toSceneSpec()).background);
  await page.evaluate(() => {
    const read = File.prototype.arrayBuffer;
    File.prototype.arrayBuffer = function() {
      if (!this.name.startsWith("slow")) return read.call(this);
      return new Promise((resolve, reject) => {
        window.finishRead = async (fail) => {
          if (fail) reject(new Error("stale read"));
          else resolve(await read.call(this));
        };
      });
    };
  });
  for (const fail of [false, true]) {
    await image.setInputFiles(pngFilePayload("first.png", background));
    await expect(fit).toBeEnabled();
    await image.setInputFiles(pngFilePayload("slow-clear.png", background));
    await clear.click();
    await page.evaluate(failed => window.finishRead(failed), fail);
    await expect(status).toBeEmpty();
    await expect(clear).toBeDisabled();
    await expect(fit).toBeDisabled();
    expect(await current()).toBeNull();
  }

  for (const fail of [false, true]) {
    const name = "sky-" + fail + ".png";
    await image.setInputFiles(pngFilePayload("slow-" + fail + ".png", background));
    await panorama.setInputFiles(pngFilePayload(name, background));
    await expect(status).toHaveText("Panorama: " + name);
    const sky = await current();
    expect(sky.panorama).toBeTruthy();
    await page.evaluate(failed => window.finishRead(failed), fail);
    await expect(status).toHaveText("Panorama: " + name);
    await expect(clear).toBeEnabled();
    await expect(fit).toBeDisabled();
    expect(await current()).toEqual(sky);
  }
});
