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
    return [
      Array.from(renderer.camera_angles()),
      Array.from(await renderer.capture_frame(128, 128, "png")),
    ];
  });
  await selector.selectOption("top");
  const [topAngles, topImage] = await probe();
  expect(topAngles).toEqual([180, 180]);
  expect(
    await page.evaluate(() => {
      try {
        window.__eidolon_renderer.setViewPreset("not-a-view");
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
});
