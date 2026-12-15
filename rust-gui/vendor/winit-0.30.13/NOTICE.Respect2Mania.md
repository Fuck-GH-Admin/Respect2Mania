# Respect2Mania changes to Winit 0.30.13

This copy comes from the crates.io release with SHA-256
`a6755fa58a9f8350bd1e472d4c3fcc25f824ec358933bba33306d0b63df5978d`.

In `src/platform_impl/linux/wayland/seat/mod.rs`, the Wayland text input object
is destroyed when the seat is removed. Its lifetime is independent of changes
to the seat's pointer, keyboard, or touch capabilities. This backports
[upstream commit f0a83481](https://github.com/rust-windowing/winit/commit/f0a83481c233c714d061356305f89bace0106f39)
from Winit 0.31.0-beta.4.

Remove this vendored copy once the GUI can use an upstream Winit release
with the fix.
