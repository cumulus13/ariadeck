# ariadeck-cli

Needs a running AriaDeck server. Server address: `--url`, else `ARIADECK_URL`, else the last login,
else http://127.0.0.1:8210. The session (not the password) is stored in `%APPDATA%\\ariadeck\\cli.json`
or `~/.config/ariadeck/cli.json`; override with `ARIADECK_CLI_CONFIG`. It lasts seven days.
Use HTTPS for remote servers. `ARIADECK_PASSWORD` skips the prompt; `ARIADECK_THEME=light` sets the light theme.

## Commands
| Command | Purpose |
|---|---|
| login [user], logout, passwd | session |
| tui (default) | interactive mode |
| list [--json] | queue |
| add URL... [--file F] [--dir D] [--out N] [--limit 2M] [-o key=value] | add |
| pause, resume, remove, up, down, top GID | control; a unique GID prefix works |
| pause-all, resume-all, purge | bulk |
| info GID, graph [--minutes N] | details and speed graphs |
| history [--search T] [--page N] [--clear] | history |
| schedule list, schedule add URL... --at "YYYY-MM-DD HH:MM" [--repeat daily] [--name N], schedule rm ID | schedules |
| options list [filter], options set k=v..., options unset k... | aria2c options |
| settings show, settings set path value | e.g. `settings set telegram.enabled true` |
| test CHANNEL, notifications | notification test and log |

## Interactive mode keys
| Page | Keys |
|---|---|
| all | 1-5 / Tab pages, arrows or j/k move, T theme, ? help, q quit |
| Downloads | a add, space/p/r pause-resume, u/d/t reorder, x remove, Enter details, P/R all, C clear, g graph range |
| History | Enter details, r again, / search, n/b page, C clear |
| Schedule | a add, x delete |
| aria2 options | Enter edit, / search, i description |
| Settings | Enter edit/toggle, t test, l log, n new window, x delete window, w password |
