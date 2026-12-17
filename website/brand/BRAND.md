# Vesper Brand Identity and Geometric Specification

Vesper's visual identity, **The Disjoint Field-Tree Prism**, is a pure polygonal construction on a canonical `256 x 256` coordinate grid with no decorative Bézier curves or external raster assets. Its geometry encodes Vesper's three substructural pillars—modal true linearity (`Mode::Linear`), second-class disjoint place projections (`inout x.{a, b}`), and one-shot lexical effect capabilities (`eff [...]`)—inside a colinear `2 : 1` **V**-cone.

The brand emitter in `crates/vesper-highlight/src/brand.rs` (and its self-hosted Vesper counterpart in `@vesper/highlight`) deterministically synthesizes the `256 x 256` mark (`vesper-mark-dusk.svg`, `vesper-mark-dawn.svg`), the `16 x 16` `.ves` favicon (`vesper-favicon-16.svg`), and the `520 x 140` horizontal wordmark lockups (`vesper-wordmark-dusk.svg`, `vesper-wordmark-dawn.svg`) directly from `ChromaPalette` tokens.

## 1. Calculus-to-Geometry Correspondence

| Geometric Element | Visual Form | Language Construct | Soundness Invariant |
| --- | --- | --- | --- |
| **Outer `2 : 1` V-Cone** | Colinear bounding rays from `(30, 34)` and `(226, 34)` to apex `(128, 230)` | Monogram **V** and `[T-CallProj]` return restoration | Projected sub-places reconverge into the caller's owned root binding at call return without `'a` lifetime annotations. |
| **Upper Root Chevron** | Wide chevron (`w_root = 38 px`) with `45°` valley cutout | Aggregate root place (`broker: Broker`) | Intact parent aggregate entering a call or `Pulse::scope` boundary prior to field-tree splitting. |
| **Prism Refraction Split** | Parallel diagonal gap (`g_split = 14 px`, slope `±1/2`) | Field-tree selector `.{index, metrics}` | Separates the aggregate parent type from non-aliasing leaf projections without heap indirection. |
| **Port Blade (Solar Amber)** | Left outer triangular blade | `sink` and `Mode::Linear` (`copy <= affine <= linear`) | Exact-once consumption across normal control flow and `Fail` early returns. |
| **Center Blade (Prism Cyan)** | Symmetric `30 px`-wide central blade terminating at apex `(128, 230)` | `inout x.{a, b}` (`PassMode::InOut`) | Exclusive mutable leaf projection isolated on both sides from sibling borrows (`Alias-XOR-Mutability`). |
| **Disjoint Negative Channels** | Dual vertical air gaps (`g_chan = 12 px`) flanking the center blade | Pairwise disjointness (`FieldTree::is_disjoint`) | Zero overlapping leaf paths (`pi_1 ∩ pi_2 = ∅`), enabling lock-free parallel mutation across sibling fibers. |
| **Starboard Blade (Lexical Iris)** | Right outer triangular blade | `in` and `eff [...]` (`EvidenceVector` in `r15` / `x28`) | Lexical effect handlers (`Storage`, `Net`, `Isa[P]`) and shared read-only views on fiber stacks. |

## 2. Parametric CAD Equations (`256 x 256` Grid)

Let `Theta = (g_chan, w_center, w_root, g_split)` govern optical weight across target display sizes while preserving strict outer V-cone colinearity.

### Outer `2 : 1` V-Cone Envelope

The outer left and right walls lie on exact rays meeting at bottom apex `(128, 230)` from top outer corners `(30, 34)` and `(226, 34)`:

```text
y_outer(x) = 34 + 2 * (x - 30)    for x in [30, 128]
y_outer(x) = 34 + 2 * (226 - x)   for x in [128, 226]
```

Because `Δy = 230 - 34 = 196` and `Δx = 128 - 30 = 98`, the outer wall slope is `Δy / Δx = 2` exactly. Every outer vertex of the root chevron, port and starboard blades, and center apex blade lies on `y = y_outer(x)`. Solving the intersection of `y_outer(x)` (slope `±2`) with the orthogonal `±1/2` refraction rays produces exact rational coordinates in `(1/3) Z` (serialized to `0.01 px` in SVG output when non-integral).

### Closed-Form Polygon Coordinates (`Theta_master = (12, 30, 38, 14)`)

1. **Upper Aggregate Root Chevron**:
   - Valley floor at `y_valley = 75` and lower chevron tip at `y_root = 75 + w_root = 113`.
   - Inner top shoulders follow a `45°` valley slope (`±1`) from `(128, 75)` to `y_top = 34`, landing on exact integers `(87, 34)` and `(169, 34)`.
   - Lower splitter rays rise from `(128, 113)` with slope `±1/2` (`y = 113 - 0.5 * |128 - x|`), intersecting `y_outer(x)` at `x_split_L = (113 - 38) / 1.5 = 50` for exact integer vertices `(50, 74)` and `(206, 74)`.
   - Canonical 8-vertex polygon: `(30,34) -> (87,34) -> (128,75) -> (169,34) -> (226,34) -> (206,74) -> (128,113) -> (50,74)`.

2. **Refraction Boundary and Central `inout` Apex Blade**:
   - Translated downward by `g_split = 14 px` to `y_refract(x) = 127 - 0.5 * |128 - x|`.
   - With half-width `w_center / 2 = 15 px`, the central blade spans `x in [113, 143]`, intersecting `y_refract` at half-integer `y = 119.5` and `y_outer` at exact integer `y = 200`.
   - Canonical 6-vertex polygon: `(128,127) -> (143,119.5) -> (143,200) -> (128,230) -> (113,200) -> (113,119.5)`.

3. **Port (`sink` / `linear`) and Starboard (`in` / `eff`) Blades**:
   - Separated from the central blade by vertical negative-space channels `x in (101, 113)` and `x in (143, 155)` of width `g_chan = 12 px`.
   - Intersecting `y_refract(x)` with `y_outer(x)` yields exact rational outer shoulders:
     - `x_outer_L = (127 - 38) / 1.5 = 178 / 3 ≈ 59.33`, `y_outer_L = 34 + 2 * (178 / 3 - 30) = 278 / 3 ≈ 92.67`
     - `x_outer_R = 256 - 178 / 3 = 590 / 3 ≈ 196.67`, `y_outer_R = 278 / 3 ≈ 92.67`
   - Port 3-vertex polygon: `(59.33,92.67) -> (101,113.5) -> (101,176)`.
   - Starboard 3-vertex polygon: `(196.67,92.67) -> (155,113.5) -> (155,176)`.
   - Note that the channel boundaries must stay inside `x_outer_L < 128 - w_center / 2 - g_chan`; for `y_refract = 127` (`x_outer_L = 59.33`), this requires `w_center / 2 + g_chan <= 68` (enforced precisely by `verify_prism_geometry` via `(y_refract - 38) * 4 < (256 - w_center - 2 * g_chan) * 3`).

### Standardized Optical Cuts

| Optical Cut | Target Viewport | Parameters `Theta = (g_chan, w_center, w_root, g_split)` | Deployment Surfaces |
| --- | --- | --- | --- |
| **Canonical Master** | `>= 32 x 32 px` and Print | `(12, 30, 38, 14)` | `vesper-lang.org` hero, `README.md`, manuscript title page, OpenGraph cards |
| **Bold App Tile** | `24 x 24`–`64 x 64 px` | `(16, 34, 42, 16)` | Desktop icons (**Vesper Lens**, **Vesper Aura**) |
| **Release Star Seal** | `>= 48 x 48 px` | `(12, 30, 38, 14)` + `evening_star_glint` | **Vesper Codex** `Verified (0 sorryAx)` badges and release emblems |
| **Micro Favicon** | `16 x 16`–`20 x 20 px` | Dedicated `16 x 16` sub-pixel grid (`1 px` channels `x in (6, 7)` and `(9, 10)`) | Browser favicons (`vesper-favicon-16.svg`), IDE `.ves` file-tree icons |

In `vesper-favicon-16.svg` (`emit_favicon_16_svg`), the `16 x 16` micro-cut aligns vertical inner blade edges to integer columns `x in {6, 7, 9, 10}` so the `1 px` negative-space air channels stay crisp without anti-aliased bridging, while outer diagonal rays use tenth-pixel coordinates (`1.5`, `2.4`, `3.1`, `4.3`, `5.7`, `7.1`, `7.6`, `8.1`, `12.9`, `13.6`, `15.5`) to preserve the `2 : 1` V-cone slope.

## 3. Perceptual OKLCH Palette, Contrast Gates, and Display Variants

**Vesper Chroma** (`crates/vesper-highlight/src/palette.rs`, manuscript Chapter 21) enforces an integer WCAG AAA `7.0 : 1` contrast gate against `bg_card` (`#111625` Dusk, `#FAF8F5` Dawn) for all six primary foreground syntax tokens, and `4.5 : 1` for comments (`lean/ChromaHighlightSafety.lean`).

| Semantic Role | CSS Token | Dusk Hex | Dusk OKLCH `(L, C, h)` | Dawn Syntax Hex (WCAG AAA) | Dawn Syntax OKLCH `(L, C, h)` | Dawn Card Ratio |
| --- | --- | --- | --- | --- | --- | --- |
| **Canvas Surface** | `--vc-bg-canvas` | `#0B0E17` | `(16.53%, 0.0197, 270°)` | `#F2EFEA` | `(95.31%, 0.0074, 81°)` | — |
| **Card Surface** | `--vc-bg-card` | `#111625` | `(20.31%, 0.0311, 269°)` | `#FAF8F5` | `(97.98%, 0.0045, 78°)` | — |
| **Root / Default Text** | `--vc-fg-primary` | `#E2E8F5` | `(93.03%, 0.0187, 266°)` | `#1B2030` | `(24.64%, 0.0315, 271°)` | `15.54 : 1` |
| **Port (`linear` / `sink`)** | `--vc-linear` | `#FFB454` | `(82.38%, 0.1408, 70°)` | `#8B3C00` | `(45.50%, 0.1234, 48°)` | `7.09 : 1` |
| **Center (`inout`)** | `--vc-inout` | `#5CCFE6` | `(79.72%, 0.1080, 213°)` | `#015C6F` | `(43.85%, 0.0786, 218°)` | `7.30 : 1` |
| **Starboard (`eff`)** | `--vc-effect` | `#D2A6FF` | `(79.70%, 0.1307, 306°)` | `#6627D0` | `(47.39%, 0.2328, 292°)` | `7.27 : 1` |
| **Proof / Wire (`0 sorryAx`)** | `--vc-wire-proof` | `#6EE7B7` | `(84.52%, 0.1299, 165°)` | `#016137` | `(43.32%, 0.1048, 156°)` | `7.37 : 1` |
| **Control Keyword** | `--vc-keyword` | `#FF8F9C` | `(77.34%, 0.1354, 13°)` | `#A71132` | `(46.81%, 0.1786, 18°)` | `7.06 : 1` |
| **Comment Trivia** | `--vc-comment` | `#8B97B3` | `(67.65%, 0.0437, 267°)` | `#55607A` | `(48.99%, 0.0441, 267°)` | `5.97 : 1` |

**Display Mark vs. Syntax Text in Dawn:** Large graphic surfaces (WCAG non-text graphical object threshold `>= 3 : 1`) in the checked-in static `vesper-mark-dawn.svg` and `vesper-wordmark-dawn.svg` files use slightly higher-chroma display accent fills (`#B85200` Port `4.73 : 1`, `#006B80` Center `5.84 : 1`, `#6B2FD6` Starboard `6.62 : 1`), whereas programmatic synthesis via `emit_prism_mark_svg(&ChromaPalette::vesper_dawn(), ...)` emits the WCAG AAA syntax tokens (`#8B3C00`, `#015C6F`, `#6627D0`) directly.

### Color Modes, Typography, and Clear Space

- **Tri-Pillar OKLCH (`BrandColorMode::TriPillarOklch`)**: Maps Root chevron to `--vc-fg-primary`, Port blade to `--vc-linear`, Center blade to `--vc-inout`, and Starboard blade to `--vc-effect`.
- **Solar Amber Accent (`BrandColorMode::SolarAmberAccent`)**: Maps Root to `--vc-fg-primary`, Port and Center to `--vc-linear`, and Starboard to `--vc-comment`.
- **Monochrome Stencil (`BrandColorMode::MonochromeStencil`)**: Renders all four polygons in `--vc-fg-primary` (`#E2E8F5` dark, `#1B2030` light, or `#000000` print/e-ink). Because negative-space air channels encode disjointness structurally, the mark remains legible in 1-bit monochrome.
- **Typography**: Lowercase **`vesper`** wordmark set in **Space Grotesk Bold (`700`)** (`font-size="84"`, `letter-spacing="-3"` in the `520 x 140` SVG lockup, with `scale(0.453125)` at `translate(12, 12)`), paired with **Inter** for UI prose and **JetBrains Mono** for code.
- **Usage Rules**: Preserve minimum clear space of `0.25 * W` on all four sides. Never apply outer blur/glow filters that bleed into the `12 px` disjoint channels, scale non-uniformly (which breaks the `2 : 1` colinear ray and orthogonal `1/2` refraction slope), or fill the negative-space channels.

## 4. Mechanized Verification and Checked-In Artifacts

- **Checked-in SVGs (`website/brand/`)**:
  - `vesper-mark-dusk.svg` and `vesper-mark-dawn.svg` (`256 x 256` canonical marks)
  - `vesper-wordmark-dusk.svg` and `vesper-wordmark-dawn.svg` (`520 x 140` wordmark lockups)
  - `vesper-favicon-16.svg` (`16 x 16` `.ves` file and browser icon; adaptive `prefers-color-scheme` wrapper in `website/favicon.svg`)
- **Lean 4 Proofs (`lean/BrandGeometrySafety.lean`)**:
  - `canonical_prism_outer_vertices_colinear`: Proves integer outer vertices `(30, 34)`, `(50, 74)`, `(113, 200)`, and `(128, 230)` lie on `OnLeftOuterVWall`.
  - `canonical_prism_rational_shoulders_colinear`: Proves the scaled rational Port and Starboard outer shoulders `(178/3, 278/3)` and `(590/3, 278/3)` satisfy exact `2 : 1` V-cone colinearity over `3x`-scaled integer coordinates.
  - `prism_three_blades_pairwise_disjoint` and `canonical_refract_cone_fit`: Prove horizontal disjointness across Port, Center, and Starboard blades for all positive `gap > 0` and verify the `y_refract = 127` cone-fit bound `halfC + gap <= 68`.
- **Emitter & Tests (`crates/vesper-highlight/src/brand.rs`)**:
  - `canonical_dusk_mark_matches_checked_in_website_svg` verifies byte-for-byte equality between `emit_prism_mark_svg` and `website/brand/vesper-mark-dusk.svg`.
