**New in 0.6.1:** the Linux version starts on Ubuntu 24.04 again. 0.6.0 needed a newer system there. If it does not start for you, install this version by hand once. Mac and Windows are the same as in 0.6.0.

**New in 0.6.0**

- **Fingers.** A two-legged model without a skeleton now gets finger bones, so it can grip, point and close its fists. A new test pose shows both fists. Your agent can correct a finger, and a hand whose skin would tear stays in one piece and says so.
- **Better automatic joints.** The first guess is about twice as close to where an artist would put the joints, also under long hair, coats and big hats. Creatures of any shape start with a draft skeleton: spine, legs, tail, neck, wings.
- **Livelier bodies.** The bust and buttocks spring with each step and settle. Ask your agent for softer or firmer. Characters you already have keep their setting.
- **Hair and sculpted models.** Long hair can be kept off the back, and holes that open under fused hair are closed.
- **More models open.** Older Sketchfab files with glossy materials are no longer refused.
- **The window** no longer freezes while it draws sprites, exports or binds a skeleton, says at once which heavy character it is opening, and tells you when something fails. The variants panel works again once you have rejected a variant with a reason, and changing the language on the launch screen stays there.
- **For agents:** long commands show their progress, and mistakes in a command or a clip are answered with what to do.

Known limits: binding a heavy sculpted model with wide sleeves takes longer than before (about 18 seconds instead of 10 on a model of a million triangles). Fingers that touch may be found as one, a hand that holds a weapon in the model may stay in one piece, and creatures get no fingers by themselves. The raised or bent arms of a posed model in wide sleeves are not guessed, so your agent places them. The skin of sculpted models stretches in extreme poses, skin that lay under hair keeps the dark colour, the marked parts cannot be edited in the window, and these models have not been tried in a game engine yet. The new version was tried by hand on Linux; on Mac and Windows only the automatic tests ran. Characters that use the new settings for hair and fingers may not open in 0.5.1 or older.

**Mac:** download `Animwright-Mac.dmg`, drag Animwright to Applications and open it. Apple has not checked this build, so macOS refuses the first time: open System Settings, Privacy & Security, and press "Open Anyway" at the bottom.

**Windows:** run `Animwright-Windows.exe`. If SmartScreen stops it, press "More info", then "Run anyway".

**Linux:** `sudo apt install ./Animwright-Linux.deb`

Then connect your agent (Claude Code, Codex, Cursor, Gemini CLI or VS Code) with the button beside its name and pick a character. No Rust or terminal is needed.

If you have version 0.2.0 or later, press the button with the new version at the top right instead (in 0.2.0 and 0.3.0 it appears once a character is open): the app updates itself.

If you have Aviato 0.1.0, which is what this app was called before, install this version and remove the old app. Characters, versions and connected agents carry over when Animwright starts.
