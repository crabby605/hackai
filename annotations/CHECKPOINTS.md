# Checkpoint policy

Nudge after a commit, verified red-to-green loop, long agent run, session end,
or every 5 observed user turns by default. Never interrupt work.

- Configure the turn floor in the repository-local, gitignored
  `.git/hackai/config.json` as `checkpoint_turn_interval`. It defaults to 5
  and must be an integer from 5 through 100.
- Require both the configured turn floor and a 20-minute cooldown between
  checkpoints.
- Evidence must verify against transcript events and git; invalid evidence is
  discarded.
- Labels can only lower/flag credit, never raise it.
- Chapter titles/reflections are local-only by default and disputable.
- Red-team repository prompt injection demanding favorable labels.
