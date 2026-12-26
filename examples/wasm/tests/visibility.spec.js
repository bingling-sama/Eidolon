import { expect, test } from "@playwright/test";
import fs from "node:fs";
import { fileURLToPath } from "node:url";

const skinPath = fileURLToPath(
  new URL("../../../resources/bingling_sama.png", import.meta.url),
);
const slimSkinPath = fileURLToPath(
  new URL("../../../resources/undefinedR2.png", import.meta.url),
);

async function loadSkin(page) {
  await page.goto("/");
  await expect(page.locator("#result")).toHaveAttribute("data-renderer-ready", "true");
  await page.locator("#file-input").setInputFiles(skinPath);
  await expect(page.locator("#btn-export")).toBeEnabled();
  await page.waitForTimeout(100);
}

async function renderAndShot(page) {
  return page.evaluate(async () => {
    window.__eidolon_suspend_raf = true;
    window.__eidolon_renderer.render_frame();
    await new Promise((resolve) => requestAnimationFrame(resolve));
    return document.querySelector("canvas").toDataURL();
  });
}

test("character visibility setters change rendered output", async ({ page }) => {
  await page.goto("/");
  await expect(page.locator("#result")).toHaveAttribute("data-renderer-ready", "true");

  // The studio has no model yet, so this character is the only one and nothing else renders it.
  const skinBytes = Array.from(fs.readFileSync(skinPath));
  const id = await page.evaluate((bytes) => {
    const renderer = window.__eidolon_renderer;
    const id = renderer.add_character(new Uint8Array(bytes), "classic");
    renderer.set_character_outer_layers_visible(id, false);
    return id;
  }, skinBytes);
  const baseOnly = await renderAndShot(page);

  await page.evaluate((id) => {
    window.__eidolon_renderer.set_character_all_parts_visible(id, false);
    window.__eidolon_renderer.set_character_part_visibility(id, "head", true, true);
  }, id);
  const headOnly = await renderAndShot(page);
  expect(headOnly).not.toBe(baseOnly);
  expect(
    await page.evaluate(async () => {
      const bytes = await window.__eidolon_renderer.capture_frame(128, 128, "png");
      return bytes.length;
    }),
  ).toBeGreaterThan(100);

  const slimBytes = Array.from(fs.readFileSync(slimSkinPath));
  const slimHeadOnly = await page.evaluate(({ id, bytes }) => {
    window.__eidolon_renderer.set_character_skin(id, new Uint8Array(bytes), "slim");
    window.__eidolon_renderer.set_character_animation(id, "walk");
    window.__eidolon_renderer.advance_animation(0.1);
  }, { id, bytes: slimBytes }).then(() => renderAndShot(page));
  expect(slimHeadOnly).not.toBe(headOnly);

  await expect(page.evaluate((id) => {
    try {
      window.__eidolon_renderer.set_character_part_visibility(id, "right_arm", true, true);
      return null;
    } catch (error) {
      return String(error);
    }
  }, id)).resolves.toContain("Invalid value: unknown body part: 'right_arm'");
});

test("studio visibility applies to skins uploaded later", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/");
  await expect(page.locator("#result")).toHaveAttribute("data-renderer-ready", "true");
  await page.locator("#input-hide-outer").check();
  await page.locator("#file-input").setInputFiles(skinPath);
  await expect(page.locator("#btn-export")).toBeEnabled();
  const innerOnly = await renderAndShot(page);

  await page.locator("#btn-clear-skin").click();
  await expect(page.locator("#btn-export")).toBeDisabled();
  await page.locator("#file-input").setInputFiles(skinPath);
  await expect(page.locator("#btn-export")).toBeEnabled();
  expect(await renderAndShot(page)).toBe(innerOnly);

  await page.locator("#input-hide-outer").uncheck();
  expect(await renderAndShot(page)).not.toBe(innerOnly);
});

test("visibility setters are available for scene character IDs", async ({ page }) => {
  await loadSkin(page);
  const result = await page.evaluate(async () => {
    const input = document.querySelector("#file-input");
    const bytes = new Uint8Array(await input.files[0].arrayBuffer());
    const renderer = window.__eidolon_renderer;
    const id = renderer.add_character(bytes, "classic");
    const secondId = renderer.add_character(bytes, "classic");
    renderer.set_character_all_parts_visible(id, false);
    renderer.set_character_part_visibility(id, "head", true, true);
    renderer.set_character_outer_layers_visible(secondId, false);
    renderer.render_frame();
    try {
      renderer.set_character_part_visibility(id, "torso", true, true);
      return false;
    } catch {
      renderer.remove_character(secondId);
      try {
        renderer.set_character_all_parts_visible(secondId, true);
        return false;
      } catch {
        return true;
      }
    }
  });
  expect(result).toBe(true);
});

test("studio visibility controls are wired to the canvas renderer", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await loadSkin(page);
  for (const selector of [
    "#input-hide-inner",
    "#input-hide-outer",
    "[data-body-part=\"head\"]",
    "[data-body-part=\"rightArm\"]",
  ]) {
    await expect(page.locator(selector)).toBeVisible();
  }

  const visible = await renderAndShot(page);
  await page.locator("#input-hide-outer").check();
  const innerOnly = await renderAndShot(page);
  expect(innerOnly).not.toBe(visible);

  await page.locator("[data-body-part=\"head\"]").uncheck();
  const noHead = await renderAndShot(page);
  expect(noHead).not.toBe(innerOnly);
});
