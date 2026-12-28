import { expect, test } from "@playwright/test";
import fs from "node:fs";
import { fileURLToPath } from "node:url";

const skinPath = fileURLToPath(
  new URL("../../../resources/bingling_sama.png", import.meta.url),
);

/** Evaluate `body` in the page after giving it a renderer of its own in `window.__pan_test`. */
async function withRenderer(page, body) {
  await page.goto("/");
  await expect(page.locator("#result")).toHaveAttribute("data-renderer-ready", "true");
  await page.evaluate(async (skinBytes) => {
    const { CanvasRenderer } = await import("/pkg/eidolon.js");
    const canvas = document.createElement("canvas");
    canvas.width = 400;
    canvas.height = 300;
    const renderer = await CanvasRenderer.new(canvas);
    window.__pan_test = {
      renderer,
      skin: new Uint8Array(skinBytes),
      capture: async () => (await renderer.capture_frame(120, 90, "png")).join(),
    };
  }, Array.from(fs.readFileSync(skinPath)));
  return page.evaluate(body);
}

test("pan_character moves a character along the camera view plane and the capture follows", async ({ page }) => {
  const result = await withRenderer(page, async () => {
    const { renderer, skin, capture } = window.__pan_test;
    const id = renderer.add_character(skin, "classic");
    renderer.set_camera(180, 90, 1);
    renderer.set_perspective_view();
    const before = Array.from(renderer.character_position(id));
    const imageBefore = await capture();

    renderer.pan_character(id, 40, 0, 300);
    const afterRight = Array.from(renderer.character_position(id));
    renderer.pan_character(id, 0, 25, 300);
    const afterDown = Array.from(renderer.character_position(id));
    const imageAfter = await capture();

    renderer.reset_character_position(id);
    renderer.set_character_rotation(id, 10, 20, 30);
    renderer.reset_character_rotation(id);
    return {
      before,
      afterRight,
      afterDown,
      reset: Array.from(renderer.character_position(id)),
      resetRotation: Array.from(renderer.character_rotation(id)),
      moved: imageBefore !== imageAfter,
    };
  });

  // Facing the default front view, screen-right is world -X and screen-down is world -Y.
  expect(result.afterRight[0]).toBeLessThan(result.before[0]);
  // f32 trig keeps a ~1e-7 residue in the untouched axes at exactly 180°.
  expect(result.afterRight[1]).toBeCloseTo(result.before[1], 6);
  expect(result.afterRight[2]).toBeCloseTo(result.before[2], 6);
  expect(result.afterDown[1]).toBeLessThan(result.afterRight[1]);
  expect(result.afterDown[2]).toBeCloseTo(result.afterRight[2], 6);
  expect(result.reset).toEqual([0, 0, 0]);
  expect(result.resetRotation).toEqual([0, 0, 0]);
  expect(result.moved).toBe(true);
});

test("non-finite position, rotation and pan values are rejected without moving the character", async ({ page }) => {
  const result = await withRenderer(page, async () => {
    const { renderer, skin } = window.__pan_test;
    const id = renderer.add_character(skin, "classic");
    renderer.set_camera(180, 90, 1);
    renderer.set_character_position(id, 1, 2, 3);

    const errors = [];
    for (const call of [
      () => renderer.set_character_position(id, NaN, 0, 0),
      () => renderer.set_character_position(id, 0, Infinity, 0),
      () => renderer.set_character_rotation(id, -Infinity, 0, 0),
      () => renderer.pan_character(id, NaN, 0, 300),
      () => renderer.pan_character(id, 0, Infinity, 300),
      () => renderer.pan_character(id, 1, 0, 0),
    ]) {
      try {
        call();
        errors.push("no-error");
      } catch (error) {
        errors.push(String(error));
      }
    }
    return {
      position: Array.from(renderer.character_position(id)),
      rotation: Array.from(renderer.character_rotation(id)),
      errors,
    };
  });

  expect(result.position).toEqual([1, 2, 3]);
  expect(result.rotation).toEqual([0, 0, 0]);
  expect(result.errors).toHaveLength(6);
  for (const error of result.errors.slice(0, 5)) {
    expect(error).toContain("must be finite");
  }
  // The zero-viewport guard reports its own message.
  expect(result.errors[5]).toContain("viewport height must be positive");
});

test("replacing a character's skin keeps its position and rotation", async ({ page }) => {
  const result = await withRenderer(page, async () => {
    const { renderer, skin } = window.__pan_test;
    const id = renderer.add_character(skin, "classic");
    renderer.set_character_position(id, 4, 5, 6);
    renderer.set_character_rotation(id, 10, 20, 30);
    renderer.set_character_skin(id, skin, "slim");
    renderer.clear_character_cape(id);
    return {
      position: Array.from(renderer.character_position(id)),
      rotation: Array.from(renderer.character_rotation(id)),
    };
  });

  expect(result.position).toEqual([4, 5, 6]);
  expect(result.rotation).toEqual([10, 20, 30]);
});

test("right drag pans the character, updates pixels, and suppresses the context menu", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/");
  await expect(page.locator("#result")).toHaveAttribute("data-renderer-ready", "true");
  await page.locator("#file-input").setInputFiles(skinPath);
  await expect(page.locator("#btn-export")).toBeEnabled();

  const canvas = page.locator("#result canvas");
  const box = await canvas.boundingBox();
  const center = { x: box.x + box.width / 2, y: box.y + box.height / 2 };

  const probe = () => page.evaluate(async () => {
    const renderer = window.__eidolon_renderer;
    const ready = () => new Promise((resolve) => requestAnimationFrame(resolve));
    await ready();
    await ready();
    window.__eidolon_suspend_raf = true;
    try {
      return [
        Array.from(renderer.character_position(0)),
        Array.from(await renderer.capture_frame(128, 128, "png")),
      ];
    } finally {
      window.__eidolon_suspend_raf = false;
    }
  });

  const [beforePos, beforeImage] = await probe();
  await canvas.hover();
  await page.mouse.move(center.x, center.y);
  await page.mouse.down({ button: "right" });
  await page.mouse.move(center.x + 100, center.y + 40);
  await page.mouse.up({ button: "right" });
  const [afterPos, afterImage] = await probe();

  expect(afterPos).not.toEqual(beforePos);
  expect(afterImage).not.toEqual(beforeImage);

  // A 100px×40px drag must move the character by exactly that many pixels: the
  // world offset equals the pixel delta times the world distance one CSS pixel
  // covers (2·4·tan(half-angle)/height, half-angle clamped like the projection).
  const lens = await page.evaluate(() => ({
    scale: window.__eidolon_renderer.camera_scale(),
    height: document.querySelector("#result canvas").clientHeight,
  }));
  const tanHalf = Math.min(
    Math.max(Math.tan((30 * Math.PI) / 180) / lens.scale, Math.tan((0.5 * Math.PI) / 180)),
    Math.tan((60 * Math.PI) / 180),
  );
  const wupp = (2 * 4 * tanHalf) / lens.height;
  // Facing the front view, screen-right is world -X and screen-down is world -Y.
  expect(afterPos[0] - beforePos[0]).toBeCloseTo(-100 * wupp, 4);
  expect(afterPos[1] - beforePos[1]).toBeCloseTo(-40 * wupp, 4);
  expect(Math.abs(afterPos[2] - beforePos[2])).toBeLessThan(1e-5);

  // The canvas swallows context menu events for right-click gestures.
  const prevented = await page.evaluate(() => {
    const canvas = document.querySelector("#result canvas");
    const event = new MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2 });
    canvas.dispatchEvent(event);
    return event.defaultPrevented;
  });
  expect(prevented).toBe(true);
});

test("Shift+left drag pans, changes pixels, and double-click resets the pan", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/");
  await expect(page.locator("#result")).toHaveAttribute("data-renderer-ready", "true");
  await page.locator("#file-input").setInputFiles(skinPath);
  await expect(page.locator("#btn-export")).toBeEnabled();

  const canvas = page.locator("#result canvas");
  const box = await canvas.boundingBox();
  const center = { x: box.x + box.width / 2, y: box.y + box.height / 2 };

  const probe = () =>
    page.evaluate(async () => {
      const renderer = window.__eidolon_renderer;
      const ready = () => new Promise((resolve) => requestAnimationFrame(resolve));
      await ready();
      await ready();
      window.__eidolon_suspend_raf = true;
      try {
        return {
          position: Array.from(renderer.character_position(0)),
          rotation: Array.from(renderer.character_rotation(0)),
          angles: Array.from(renderer.camera_angles()),
          image: (await renderer.capture_frame(96, 96, "png")).join(),
        };
      } finally {
        window.__eidolon_suspend_raf = false;
      }
    });

  const before = await probe();
  await canvas.hover();
  await page.mouse.move(center.x, center.y);
  await page.keyboard.down("Shift");
  await page.mouse.down();
  await page.mouse.move(center.x + 60, center.y + 30);
  await page.mouse.up();
  await page.keyboard.up("Shift");

  const panned = await probe();
  expect(panned.position).not.toEqual([0, 0, 0]);
  expect(panned.image).not.toEqual(before.image);
  // Only the character moves: rotation and the orbit are untouched.
  expect(panned.rotation).toEqual(before.rotation);
  expect(panned.angles).toEqual(before.angles);

  await page.mouse.dblclick(center.x + 60, center.y + 30);
  expect((await probe()).position).toEqual([0, 0, 0]);
});

test("a right drag released outside the canvas still suppresses the page context menu", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/");
  await expect(page.locator("#result")).toHaveAttribute("data-renderer-ready", "true");
  await page.locator("#file-input").setInputFiles(skinPath);
  await expect(page.locator("#btn-export")).toBeEnabled();

  const canvas = page.locator("#result canvas");
  const box = await canvas.boundingBox();
  const start = { x: box.x + box.width / 2, y: box.y + box.height / 2 };

  await canvas.hover();
  await page.mouse.move(start.x, start.y);
  await page.mouse.down({ button: "right" });
  await page.mouse.move(start.x + 40, start.y + 20);
  // The window-level listener keeps blocking `contextmenu` while the drag is held,
  // even when the pointer has left the canvas (and on Windows, on mouseup).
  const duringDrag = await page.evaluate(() => {
    const event = new MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2 });
    document.body.dispatchEvent(event);
    return event.defaultPrevented;
  });
  await page.mouse.up({ button: "right" });
  expect(duringDrag).toBe(true);

  // Once the drag has ended and the cleanup timer has run, the page menu is free again.
  await page.waitForTimeout(400);
  const afterDrag = await page.evaluate(() => {
    const event = new MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2 });
    document.body.dispatchEvent(event);
    return event.defaultPrevented;
  });
  expect(afterDrag).toBe(false);
});

test("re-uploading a skin in the demo keeps the pan while the camera resets", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/");
  await expect(page.locator("#result")).toHaveAttribute("data-renderer-ready", "true");
  await page.locator("#file-input").setInputFiles(skinPath);
  await expect(page.locator("#btn-export")).toBeEnabled();

  await page.evaluate(() => window.__eidolon_renderer.pan_character(0, 40, 20, 300));
  const panned = await page.evaluate(() =>
    Array.from(window.__eidolon_renderer.character_position(0))
  );
  expect(panned).not.toEqual([0, 0, 0]);

  // A second upload goes through set_character_skin on the same character id.
  await page.locator("#file-input").setInputFiles(skinPath);
  await page.waitForFunction(
    (previous) => {
      const renderer = window.__eidolon_renderer;
      return (
        renderer
        && renderer.get_character_count() === 1
        && JSON.stringify(Array.from(renderer.character_position(0))) === JSON.stringify(previous)
      );
    },
    panned,
  );
  expect(
    await page.evaluate(() => Array.from(window.__eidolon_renderer.character_position(0))),
  ).toEqual(panned);
});
