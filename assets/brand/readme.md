# whelmo

A violet wave folds into a w. The coral sun is the one thing you can pick out above the swell, like a pattern emerging from a busy day. The space between the two shapes keeps the sun distinct even in a one-colour menu bar. Beside the mark the lettering is "helmo", because the mark is the W.

Always write whelmo in lowercase, even at the start of a sentence. The hand-drawn e tilts up like a smile and the l curls at the foot. Keep the lettering as outlines so every platform shows the same name.

| File | Use |
| --- | --- |
| `mark.svg` | Standalone symbol. The landing favicon is an identical copy. |
| `lockup.svg` | Mark and the "helmo" lettering beside it; read together they say whelmo. Light and dark colours for use on paper or night. |
| `wordmark.svg` | Full "whelmo" lettering alone, for use without the mark. Set `color` on the inline SVG to choose its ink. |
| `mono.svg` | Single-colour symbol in `currentColor`. Source for the 36 × 36 RGBA tray template. |
| `icon.svg` | macOS icon with an 824 × 824 rounded tile inside the 1024 grid. |
| `icon-square.svg` | Opaque, full-bleed app icon for platforms that apply their own mask. |
| `splash.svg` | Transparent 1024 launch image. The 512 symbol sits in the middle, so a 200 px launch image lines up with the 100 px app drawing. |

Use violet `#5B4CF5` and coral `#E04F2C` on light surfaces. On night `#0E0C24`, use violet `#9D90FF`, coral `#FF7A59` and lettering `#F4F1FF`. The landing page uses its own paper and chalk inks. Keep the icon gradients on the app tiles only.

## Updating the artwork

The app and landing page share `geometry.rs`. Its tests compare the wave, sun and lettering with these exports. Keep the path order and coordinates in sync. Leave at least one sun radius of clear space around the mark in layouts. At small sizes use the symbol on its own.

From the repository root, regenerate the favicon and tray template with ImageMagick 7, then check the artwork.

```sh
cp assets/brand/mark.svg assets/landing/favicon.svg
magick -background none -size 576x576 assets/brand/mono.svg \
  -filter Box -resize 36x36 -depth 8 -strip PNG32:assets/app/tray/icon.png
xmllint --nonet --noout assets/brand/*.svg assets/landing/favicon.svg
```
