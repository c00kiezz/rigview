# Fonts

The theme fonts bundled into Rigview. All three are variable fonts under the SIL Open Font License 1.1, and their license files sit next to them. The Windows theme uses Segoe UI Variable, which is read from Windows and not bundled.

| File | Theme | Source | Changes |
| --- | --- | --- | --- |
| `Inter.ttf` | Graphite | [google/fonts `ofl/inter/Inter[opsz,wght].ttf`](https://github.com/google/fonts/tree/main/ofl/inter) | Private-use characters (U+E000–U+F8FF) removed, see below |
| `Manrope.ttf` | Midnight | [google/fonts `ofl/manrope/Manrope[wght].ttf`](https://github.com/google/fonts/tree/main/ofl/manrope) | None |
| `IBMPlexSans.ttf` | Sand | [google/fonts `ofl/ibmplexsans/IBMPlexSans[wdth,wght].ttf`](https://github.com/google/fonts/tree/main/ofl/ibmplexsans) | None (its license reserves the name "Plex" for unmodified files) |

## Why Inter is subset

Rigview's icons come from the Phosphor icon font, which uses the private-use area. egui draws each character with the first font in the list that has it, and the text font comes first. Inter has its own glyphs at 307 of Phosphor's codepoints, so its letters showed up in place of icons. The fix drops just those characters, keeping every other character, the weight and optical-size axes, and all features:

```
pyftsubset "Inter[opsz,wght].ttf" --unicodes="U+0000-DFFF,U+F900-10FFFF" --layout-features='*' --name-IDs='*' --name-legacy --name-languages='*' --glyph-names --notdef-glyph --notdef-outline --output-file=Inter.ttf
```

(fontTools 4.55.3.) The test `bundled_fonts_never_hide_an_icon_rigview_draws` in `src/theme.rs` fails if any bundled font covers an icon Rigview uses.
