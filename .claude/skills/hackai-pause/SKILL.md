---
name: hackai-pause
description: Pause HackAI collection in the current project.
disable-model-invocation: true
---
Only act when the user explicitly invokes this command. Run `hackai pause` from the current project for the default 30-minute pause. If the user provides a duration, accept only a whole number of minutes from 1 to 1440 and run `hackai pause --minutes N` with that number. Ask for clarification if the duration is invalid. Report the CLI result.
