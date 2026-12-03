# Universal Render verification

Actual screenshots of the native macOS debug build, driven with real button clicks. The provider is explicitly labeled **Scripted fixture · no model**; this exercises Foyer's provider/tool loop without an API key or network model. These are application captures, not mockups.

| Capture | Hours | Rate (USD) | Dependent estimate (USD) |
| --- | ---: | ---: | ---: |
| [Initial](01-initial.png) | 20 | 75 | 1,500 |
| [Increase hours](02-hours-updated.png) | 25 | 75 | 1,875 |
| [Increase rate](03-rate-updated.png) | 25 | 100 | 2,500 |

The same bar moves from 50% to 62.5% to 83.3% of its 3,000 USD scale. All components sit directly in the existing timeline measure, with no enclosing cards or secondary scroll surface.

Reproduce with `cargo run` and `AETHER_DEMO=universal` in the environment. Demo mode does not read or write the user's configuration or history.

Regression coverage: `cargo test universal -- --test-threads=1` exercises the real scripted provider loop, strict catalog validation, rejection of execution fields, local edits after turn completion, codec replay, background writer/reload, continued interaction after restoration, and button clicks in a 1,000-unit history. Changing hours changes only its control, the dependent metric and bar revisions; the rate and historical rows retain their revisions. The next unchanged frame derives no rows. No Markdown is reparsed for the local edit.

Final validation: `cargo test -- --test-threads=1` passed 325 tests with 6 existing ignored tests; `cargo test universal -- --test-threads=1` passed all 5 focused regressions. `cargo build` passed. UI timing observations are debug CPU preparation counters, not a release GPU frame-rate measurement.
