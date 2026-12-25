# Third-party notices

cracktivity's own source is MIT-licensed (see `LICENSE`). This file lists the
third-party assets that ship inside the app binary and the notices their
licenses require.

## Fluent UI System Icons (@fluentui/react-icons)

- Source: https://github.com/microsoft/fluentui-system-icons
- License: MIT

```
MIT License

Copyright (c) Microsoft Corporation.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## AI models

Downloaded on demand, never bundled:

- `chirag-gamer/cracktivity-email-qwen3-0.6b` (LOW tier, D-048): the
  cracktivity project's own fine-tune, CC BY-NC-SA 4.0.
- Qwen / Phi-4 fallback pins: Apache-2.0 / MIT respectively, per their model
  cards on HuggingFace at the pinned revisions in
  `src-tauri/src/ai/models.rs`.

## Color themes (D-058)

The named color themes in Settings → Appearance (`src/shared/palettes.ts`)
reuse color values from these MIT-licensed projects. Some secondary text and
status colors were adjusted to meet WCAG AA. No theme files or code are
bundled, only hex values.

| Theme | Source | License |
|---|---|---|
| One Dark Pro | https://github.com/Binaryify/OneDark-Pro | MIT |
| Dracula | https://github.com/dracula/visual-studio-code | MIT |
| GitHub Dark / Light | https://github.com/primer/github-vscode-theme | MIT |
| Tokyo Night | https://github.com/tokyo-night/tokyo-night-vscode-theme | MIT |
| Catppuccin Mocha / Latte | https://github.com/catppuccin/vscode | MIT |
| Nord | https://github.com/nordtheme/visual-studio-code | MIT |
| Solarized Light | https://github.com/altercation/solarized | MIT |
| Gruvbox Dark | https://github.com/jdinhify/vscode-theme-gruvbox | MIT |

## Fonts

None bundled; the app uses the system font stack (Segoe UI Variable with
fallbacks), which is licensed with Windows itself.

## Phase 11 Rust crates bundled in binary

- `calcard` (`Apache-2.0 OR MIT`) — iCalendar / VTIMEZONE / RRULE parsing for invite calendar support.
- `tauri-winrt-notification` (`MIT OR Apache-2.0`) — Windows WinRT toast notifications.
- `tauri-plugin-prevent-default` (`MIT OR Apache-2.0`) — WebView2 native context-menu & browser shortcut suppression.

## Split View UI (D-059)

- `dockview-react` (`MIT`) — https://github.com/mathuo/dockview — zero-dependency split/dock layout manager used for multi-pane mailbox views.
