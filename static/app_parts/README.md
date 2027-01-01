# app.js parts

`static/app.js` is served as the concatenation, in filename order, of the
`*.js` files in this directory (see `APP_JS` in `src/web/mod.rs`, assembled
with `concat!` at compile time). The parts are contiguous slices of one
single IIFE — part 01 opens it, part 14 closes it — so a part on its own is
not valid standalone JavaScript and parts must be edited with the shared
closure scope in mind. The split exists purely so a feature area can be
found and edited without scrolling a 4,400-line file; the served bytes are
exactly the concatenation.
