# Agent artwork in Furin Settings

Setup and step 4 of the setup guide use the same integration rows. The overview shows an aggregate connection count. The menu bar uses Furin’s own template icon. Grok Build shares the Cursor integration. Other Agents represents the generic integration.

The former badges used SVG artwork rasterized to 64 × 64 PNGs, displayed at 32 pt with the same colors in both appearances. Their original files carried no source attribution. The replacements live in `macos/FurinSense/Sources/FurinSettings/AgentIcons/`. Suffixes name the **Furin window appearance**. The layout fits each image proportionally inside a 32 pt square.

| Integration | Former badge | Artwork in dark and light windows | Source |
| --- | --- | --- | --- |
| Claude Code | Orange Claude star on cream tile | The official orange star in both appearances, with 4 pt insets | [Claude site icon](https://claude.com/icon.svg) |
| Codex | White OpenAI knot on a dark tile | The Codex cloud and terminal prompt on the official white tile in dark windows and charcoal tile in light windows. Both are 192 px PNGs downsampled from 1024 px originals. | [OpenAI desktop client](https://openai.com/codex/), signed bundle identifier `com.openai.codex`, version 26.1215.41732, resources `icon-codex-light.png` and `icon-codex-dark-color.png` |
| Antigravity | Multicolor arch on a white tile | Google's transparent 276 px PNG retains the arch’s gradient and native margins on both surfaces | [Google Antigravity site icon](https://antigravity.google/assets/image/antigravity-logo.png) |
| Pi | White pixel mark on a dark tile | The official mark's three SVG paths use the primary label color, light in dark windows and dark in light windows | [Pi site icon](https://pi.dev/favicon.svg) |
| Oh My Pi | White pi with an orange plug on a dark tile | Current magenta, violet and cyan pi on its original dark rounded square in both appearances | [Oh My Pi site icon](https://omp.sh/favicon.svg) |
| OpenCode | White and gray block on a dark rounded tile | Transparent two-tone SVG with a light outer stroke in dark windows and a dark one in light windows | [Official dark-window SVG](https://raw.githubusercontent.com/anomalyco/opencode/2aff503abaa903e137092e3399043918011ad6d7/services/site/public/brand/files/opencode-logo-transparent-dark.svg) · [Light-window SVG](https://raw.githubusercontent.com/anomalyco/opencode/2aff503abaa903e137092e3399043918011ad6d7/services/site/public/brand/files/opencode-logo-transparent-light.svg) |
| Cursor | One monochrome rounded cube badge | Cursor’s two site SVGs supply their own margins, tile and outline for each appearance | [Official dark-window SVG](https://cursor.com/marketing-static/favicon.svg) · [Light-window SVG](https://cursor.com/marketing-static/favicon-light.svg) |
| Other Agents | Terminal prompt on a cream tile | Furin’s original vector badge with a larger prompt and thicker strokes for both appearances | Furin |

Third-party names and marks belong to their respective owners. The artwork identifies the corresponding integrations.
