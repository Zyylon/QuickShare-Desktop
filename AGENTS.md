---
description: Workspace rules for QuickShare-Desktop (git commits, private audit backup, 100% Rust).
---

# QuickShare-Desktop Agent Rules

1. **No Unsolicited Commits or Pushes:** Do **not** run `git commit` or `git push` unless the user explicitly instructs you to commit or push.
2. **Keep `APK_PROTOCOL_AUDIT.md` Private:** Never stage, commit, or push `APK_PROTOCOL_AUDIT.md` to git or reference it in public documentation; keep it strictly as a local untracked backup.
3. **100% Rust Codebase:** Keep the desktop application and UI 100% Rust (`eframe`/`egui` + `rfd`); do not reintroduce Python UI scripts.
4. **Even UI/UX Spacing & Padding:** Follow a consistent spacing scale (`4px`, `8px`, `12px`, `16px`, `20px`) across cards, headers, gaps, and inner margins. Give every button, chip, and pill symmetric, generous horizontal padding (`14px–16px`) so labels never sit flush against borders.
5. **No Text Clipping or Visual Clutter:** Never let labels, paths, or borders clip, overflow, or feel cramped—size containers from content + padding (not tight fixed widths), truncate dynamic strings cleanly, use crisp vector icons rather than mixed emojis, and keep layouts balanced and native-feeling rather than uneven or generic.
