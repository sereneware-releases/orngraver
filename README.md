# Orngraver

Orngraver is a desktop studio for designing guilloché patterns — the dense,
interwoven line work traditionally found on certificates, banknotes, seals,
and ornamental engravings.

Patterns are built as a visible recipe: guides define base paths, movements add
waves along them, and fills weave between earlier results. The recipe graph and
finished artwork stay side by side while you edit, with live controls for
frequency, phase, amplitude, symmetry, modulation, repeats, ink, and stroke.

![Orngraver interface](assets/ui.png)

## Highlights

- Templates for medallions, borders, weaves, lattices, and spirals.
- Ellipse, line, rectangle, and spiral guides.
- Waves, coils, figure eights, saws, brace loops, petals, zigzags, notches,
  offsets, polygon chords, and blend fills.
- Multi-select editing, visual connections, undo/redo, and repeat copies.
- Save editable `.orngraver` projects; export SVG or high-resolution PNG.

## Build and run

Requires a current Rust toolchain ([rustup](https://rustup.rs/)).

```sh
cargo run --release
```

To compile a standalone release executable:

```sh
cargo build --release
```

The binary is written to `target/release/orngraver`.

## More

- `MECHANICS.md` — geometry and repeat behavior specification.
- `LICENSE` — MIT license for the code and project artwork.
- `assets/ALLO-OFL.txt` — SIL Open Font License for the bundled Allo fonts.
