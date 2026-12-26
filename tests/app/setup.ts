import "@testing-library/jest-dom/vitest";
import { afterEach } from "vitest";

import i18n from "../../app/i18n";

// jsdom lacks the pointer-capture APIs that radix primitives use; stub them so
// interactions work in tests once your app adds radix-based components.
if (!Element.prototype.hasPointerCapture) {
  Element.prototype.hasPointerCapture = () => false;
}
if (!Element.prototype.setPointerCapture) {
  Element.prototype.setPointerCapture = () => {};
}
if (!Element.prototype.releasePointerCapture) {
  Element.prototype.releasePointerCapture = () => {};
}

// jsdom lacks ResizeObserver, which some radix primitives need; stub it so
// components using it render in tests.
if (typeof globalThis.ResizeObserver === "undefined") {
  class ResizeObserverStub {
    observe() {}
    unobserve() {}
    disconnect() {}
  }
  globalThis.ResizeObserver =
    ResizeObserverStub as unknown as typeof ResizeObserver;
}

afterEach(async () => {
  await i18n.changeLanguage("en");
  delete document.documentElement.dataset.theme;
});
