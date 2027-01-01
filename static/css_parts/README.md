# app.css parts

`static/app.css` is served as the concatenation, in filename order, of the
`*.css` files in this directory (see `APP_CSS` in `src/web/mod.rs`,
assembled with `concat!` at compile time). Parts split at the stylesheet's
own banner sections, so cascade order is unchanged. A few provably-safe
duplicate selector blocks were merged before the split (later block's
declarations appended to the first block only when no intervening rule of
equal-or-higher specificity declares a related property); deeper
consolidation of the remaining duplicate selectors needs per-component
visual review and was deliberately not done blind.
