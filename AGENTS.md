# Repository instructions

## GitHub release notes

Use `iBasso DC04 Pro Tray vX.Y.Z` as the release title. Compare the previous release tag with the release commit, then open the release body with short English bullets about what changed for users.

- `### features` for new capabilities and where to use them.
- `### enhancements` for improvements to existing behavior.
- `### fix` for the symptom and, when relevant, the condition that triggered it.

Use the lowercase headings above in that order and omit empty sections. Add `### breaking changes` or `### security` ahead of the regular sections when relevant. Keep each bullet to one change. Prefix it with a component such as `tray:` or `cli:` when that helps readers scan. Use backticks for commands and exact identifiers. For hardware changes, distinguish DAC readback from the last setting the app sent, and mention device or Windows limits when they affect use.

After the summary, include `## What's Changed` with merged PR titles, authors, and links when available. Keep dependency-only updates in that list unless they affect users. Include `## New Contributors` when there are first-time contributors. End with a `Full Changelog` link to the GitHub comparison between the previous and current release tags.

This format follows the [Seelen UI release notes](https://github.com/eythaann/Seelen-UI/releases/tag/v2.8.11).
