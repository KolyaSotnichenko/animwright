**New in 0.5.1:** long hair and sleeves of models made in one piece swing wider and slower, also in clips you already have. Skin tears less where many bones meet, once the model is bound again. Your agent can look closely at any joint, and is told when a knee stays bent, when the hips lean in the model, and how far hair swings.

**New in 0.5.0:** your agent can rig a sculpted model that is one piece with its hair, sleeves and skirt. It marks the parts on pictures of the model, and Animwright gives them bones, shares out the skin and lets them swing with the motion.

Known limits: the skin of such models stretches in extreme poses (arms straight up, a deep squat) and has rough edges where sculpted parts are fused, the marked parts cannot be edited in the window, and these models have not been tried in a game engine yet. Characters made with these parts do not open in 0.4.0 or older.

**Mac:** download `Animwright-Mac.dmg`, drag Animwright to Applications and open it. Apple has not checked this build, so macOS refuses the first time: open System Settings, Privacy & Security, and press "Open Anyway" at the bottom.

**Windows:** run `Animwright-Windows.exe`. If SmartScreen stops it, press "More info", then "Run anyway".

**Linux:** `sudo apt install ./Animwright-Linux.deb`

Then connect your agent (Claude Code, Codex, Cursor, Gemini CLI or VS Code) with the button beside its name and pick a character. No Rust or terminal is needed.

If you have version 0.2.0 or later, press the button with the new version at the top right instead (in 0.2.0 and 0.3.0 it appears once a character is open): the app updates itself.

If you have Aviato 0.1.0, which is what this app was called before, install this version and remove the old app. Characters, versions and connected agents carry over when Animwright starts.
