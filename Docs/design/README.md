# Kairo visual identity

This is the design record for the client surface. It describes what the code
actually implements, not an aspiration: every value below exists in
`apps/kairo-android/kairo-core/.../ui/theme/KairoTheme.kt`,
`apps/kairo-android/app/.../ui/theme/IosShellTheme.kt` or `SquircleShape.kt`.
If the two ever disagree, the code wins and this file is wrong.

`Docs/ui/` is a legacy TypeScript/React web shell. It is **not** product
material and must not inform app design.

## Palette

Dark is the reference surface. Slate carries structure, teal is the single
accent, indigo is the secondary accent and never a primary action colour.

| Token | Value | Use |
|---|---|---|
| `surface` | `#10151C` | app background |
| `surfaceContainer` | `#1A222C` | panels and sheets |
| `surfaceContainerHigh` | `#222B37` | raised panel |
| `onSurface` | `#E3E9F2` | primary text |
| `onSurfaceVariant` | `#A9B6C7` | secondary text |
| `outline` | `#7D8CA1` | dividers |
| `outlineVariant` | `#38455A` | hairlines inside surfaces |
| `Wire` | `#55698A` | structural edge of framed panels |
| `primary` | `#6FD9C9` | single accent |
| `secondary` | `#B4C4FF` | secondary accent, informational only |

`dynamicColor = false`. Material You would recolour the OS from the wallpaper;
an identity that changes with the wallpaper is not an identity.

## Type ramp

Seven sizes, and no eighth. Material's default ramp is fifteen steps; every
`Typography` role is aliased onto one of these seven, so a component that wants
a size outside the ramp has to change the ramp, not sneak in a `.sp` literal.

| Step | Size / line height | Weight | Tracking |
|---|---|---|---|
| `DisplayText` | 34 / 41 sp | Bold 700 | −0.4 |
| `TitleText` | 28 / 34 sp | SemiBold 600 | −0.2 |
| `HeadlineText` | 22 / 28 sp | SemiBold 600 | −0.1 |
| `BodyText` | 17 / 22 sp | Normal 400 | −0.2 |
| `SubheadText` | 15 / 20 sp | Normal 400 | 0 |
| `FootnoteText` | 13 / 18 sp | Normal 400 | 0 |
| `CaptionText` | 11 / 13 sp | Medium 500 | +0.3 |

Role mapping: `displayLarge`/`displayMedium` → Display, `displaySmall`/
`headlineLarge` → Title, `headlineMedium`/`headlineSmall`/`titleLarge` →
Headline, `titleMedium`/`labelLarge` → Body in Medium, `titleSmall` → Subhead
in Medium, `bodyLarge` → Body, `bodyMedium` → Subhead, `bodySmall` → Footnote,
`labelMedium` → Footnote in Medium, `labelSmall` → Caption.

## Shape

One rule for every framed surface, in `frameCornerRadius(height)`:

```
r = clamp(0.22 * height, 6.dp, 24.dp)
```

Nested content that is clipped to the parent's silhouette uses
`framedShape(height, contentPadding)`, which subtracts the padding so the inner
radius tracks the outer edge.

App icons are the exception: they use `AppIconShape`, a superellipse sampled
from `|x|^n + |y|^n = 1` (n = 4.5, corner radius 22.37% of the side) because
iOS icons have continuous curvature, not circular arcs.

## Material

- Panels are opaque surfaces with a 1dp `Wire` border. They are **not** called
  "glass".
- There is no blur in the client today. Frosted panels currently use an alpha
  fill over the surface colour, which reads as translucency but is not a
  backdrop blur. The council records this as an objection, correctly: real blur
  needs a captured backdrop (RenderEffect on API 31+ or an equivalent), which is
  not implemented.
- Shadows exist only while a screen is being dragged for the back gesture; at
  rest the surfaces are flat. A permanently elevated card is a web dashboard
  habit.

## Motion

Springs, in `IosMotion`:

| Name | Damping | Stiffness | Used for |
|---|---|---|---|
| `offsetSpring` | 0.82 | medium | push/pop transitions (IntOffset) |
| `snappy` | 0.78 | medium | press-in on tappables |
| `smooth` | 0.86 | medium-low | modal present/dismiss |
| `bouncy` | 0.62 | medium | press release |
| `momentum` | 0.80 | low | back-gesture settle, carries release velocity |

The interactive back gesture consumes nothing until the finger passes
horizontal slop, so a vertical scroll that starts in the left 28dp reaches the
list underneath. Grabbing a settling screen continues from the card's current
position, and the release spring starts with the measured flick velocity.

## Hit targets

44dp minimum for anything tappable, including buttons whose visible glyph is
smaller.

The earlier design note claimed three `IconButton`s at 16–18dp were violations.
That was wrong, and it is corrected here rather than repeated: those sizes are
applied to the `Icon` *glyph* inside a default Material 3 `IconButton`, which
reserves 48dp through `minimumInteractiveComponentSize()`. The layout box is
48dp; only the picture is small. Measured sites: `HomeScreen` notification
dismiss, `KairoFilesActivity` row delete, `KairoSystemActivity` notification
dismiss.

Other tappables were checked the same way (`HomeIcon` ≥48dp tall,
`ControlTile` 104dp, notification rows 48dp, breadcrumbs
`sizeIn(minWidth = 48.dp, minHeight = 48.dp)`, terminal row close 48dp). No
sub-44dp target is currently known. If one appears, it is a bug, not a
documented exemption.

## Refusals

- No fake blur, no "liquid glass" label on an opaque fill.
- No duplicated host screens in the client: Files, Terminal and System are host
  activities reached over the remote surface.
- No invented app list: the home screen and switcher show windows the host
  reports, and say so when there are none.
- No claim of "100% iOS" while the home indicator, dock, sheets and typography
  scaling are not complete.
