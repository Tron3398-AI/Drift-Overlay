# Drift Overlay Brand Assets

## Palette

- Void: `#0B0C10`
- Surface: `#1A1D24`
- Surface 2: `#1F2833`
- Line: `#222630`
- Cyan gradient: `#00F5D4` → `#00B4D8`
- Violet gradient: `#7B2CBF` → `#9D4EDD`
- Violet text: `#E0AAFF`
- White: `#FFFFFF`

## Fonts

- Display: Montserrat 900 italic
- Body: Inter

The SVG wordmark uses text with Montserrat/Inter declarations and is the source of truth. Raster exports may fall back to installed system fonts if those families are unavailable.

## Files

- `drift-icon.svg`: Primary app icon source for UI, favicon, and future raster exports.
- `drift-wordmark.svg`: Full wordmark lockup on its own dark card (marketing, social previews, README).
- `drift-wordmark-flat.svg`: Background-free wordmark, cropped tight — use this for in-app and in-page placement over Drift surfaces.
- `drift-icon-1024.png`: 1024×1024 raster source used to generate the Tauri icon set.
- `drift-wordmark-1600.png`: 1600px-wide raster wordmark preview/export.

Frontend copies live in:

- `apps/desktop/public/drift-icon.svg`
- `apps/desktop/public/drift-wordmark.svg`
- `web/assets/drift-icon.svg`
- `web/assets/drift-wordmark.svg`
- `web/favicon.svg`

## License

The project assets use the [MIT license](../../LICENSE).
