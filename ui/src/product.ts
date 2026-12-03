// The product's name wherever a person reads it in the console (RL-04, ADR 0041): the window
// title (`index.html` reads it at build time, see `vite.config.ts`), the first screen, the
// display. The engine keeps the same name in `dj_core::PRODUCT_NAME`; change both together when
// a name is cleared. Commands such as `dj bench` name the program, not the product.

/** The product's name. */
export const PRODUCT_NAME = "dj";
