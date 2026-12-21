# Known limitations

## Platforms
- Built and tested on Windows 10 and Linux (x86-64). macOS is outside the supported platforms.
- There is no installer or signed binary; build from source.

## Verification
- The signing key is a file in your user account. It stops a record from *claiming* verification, but a program running as you could read the key and
  forge evidence. For a result that matters, run verification yourself.
- Building Lean runs project code. A malicious project could make Lean's own output misleading. Verification establishes what your toolchain reports, not protection from an adversary.
- Evidence made on another machine is shown but does not count there. Each machine verifies for itself.
- The source scan that finds declarations is textual. Names created by macros are verified correctly if you give the file, but cannot be located automatically.
- The application cannot tell whether a Lean statement matches the informal one. That is a human decision, and it is recorded as one.

## Mathematics
- Obligations and support reflect recorded dependencies only. A gap nobody recorded is invisible.
- Typesetting covers common KaTeX-style LaTeX, not full TeX. `\newcommand` definitions are not shared between formulas.

## Files
- A conflicting write is detected by comparing contents immediately before replacing the file. Another program writing within that same instant can still win
  or lose; backups are kept.
- File notifications can be missing on network drives. Use F5.
- In git history, the application reads only. It does not resolve merge conflicts in records.

## Interface
- Tables list at most 100,000 rows; plots are scatter plots only. SVG and PDF outputs are not displayed.
- Nested "any of" groups inside a strategy are edited as JSON.
- Exact downstream counts are computed up to 40,000 records.
- Splitters and some text fields have no accessible name for screen readers.
- The interface is dark and in English only.
- The token figure is characters divided by four.
