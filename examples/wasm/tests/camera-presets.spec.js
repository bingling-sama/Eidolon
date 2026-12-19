import { expect, test } from "@playwright/test";
import { fileURLToPath } from "node:url";

const skinPath = fileURLToPath(
  new URL("../../../resources/bingling_sama.png", import.meta.url),
);

test("camera presets persist across frames and an invalid WASM preset is atomic", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/");
  await expect(page.locator("#result")).toHaveAttribute("data-renderer-ready", "true");
  await page.locator("#file-input").setInputFiles(skinPath);
  await expect(page.locator("#btn-export")).toBeEnabled();

  const selector = page.getByLabel("Camera View");
  const probe = () => page.evaluate(async () => {
    const renderer = window.__eidolon_renderer;
    const ready = () => new Promise((resolve) => requestAnimationFrame(resolve));
    await ready();
    await ready();
    // The async capture borrows the renderer until GPU readback completes.
    window.__eidolon_suspend_raf = true;
    try {
      return [
        Array.from(renderer.camera_angles()),
        Array.from(await renderer.capture_frame(128, 128, "png")),
      ];
    } finally {
      window.__eidolon_suspend_raf = false;
    }
  });
  await selector.selectOption("top");
  const [topAngles, topImage] = await probe();
  expect(topAngles).toEqual([180, 180]);
  expect(
    await page.evaluate(() => {
      try {
        window.__eidolon_renderer.set_view_preset("not-a-view");
        return false;
      } catch (error) {
        return String(error).includes("unknown view preset");
      }
    }),
  ).toBe(true);
  expect(await probe()).toEqual([topAngles, topImage]);

  await selector.selectOption("isometric");
  const [isometricAngles, isometricImage] = await probe();
  expect(isometricAngles[0]).toBe(225);
  expect(isometricAngles[1]).toBeCloseTo(125.264, 3);
  expect(isometricImage).not.toEqual(topImage);
  await selector.selectOption("perspective");
  const [perspectiveAngles, perspectiveImage] = await probe();
  expect(perspectiveAngles).toEqual(isometricAngles);
  expect(perspectiveImage).not.toEqual(isometricImage);

  await selector.selectOption("custom");
  expect(await probe()).toEqual([isometricAngles, isometricImage]);
  await selector.selectOption("front");
  await page.locator("#result canvas").hover();
  await page.mouse.down();
  await page.mouse.move(120, 80);
  await page.mouse.up();
  await expect(selector).toHaveValue("custom");
  const [customAngles, customImage] = await probe();
  expect(customAngles).not.toEqual([180, 90]);
  await selector.selectOption("top");
  await selector.selectOption("custom");
  expect(await probe()).toEqual([customAngles, customImage]);
});
