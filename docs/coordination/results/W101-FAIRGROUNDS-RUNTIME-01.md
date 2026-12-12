# Fairgrounds CLI runtime and first admission check

November 20, 2026. `--cli fairgrounds-visit` is wired to the shared scheduler, exact window identity, foreground and hard-stop checks, and countdown. It uses window-only evidence before X and after each action. Dismissal requires the same close control in two separately captured selector frames. The shared Idle finalizer can run after a fresh return to the sigil. A focus pause between released actions requires a new countdown and frame before continuing.

## Offline verification

- Set `MAELSTROM_FAIRGROUNDS_REPLAY_FRAME` to the retained Bastion PNG and ran `dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj -c Release --no-restore -m:1 -p:UseSharedCompilation=false -warnaserror --filter 'FullyQualifiedName~W101Fairgrounds|FullyQualifiedName~W101MenuRecognitionTests|FullyQualifiedName~MaelstromCliTests|FullyQualifiedName~PetDanceMenuInputTests|FullyQualifiedName~W101RoutineIdleTests'`. Exit 0, 146 passed. Receipt `.local/bastion-observe-4c42046f/fairgrounds-runtime-01.trx`.
- Scoped whitespace formatting, whitespace verification, and analyzer verification exited 0.

## First live admission

Window inventory and a two-second game-only capture exited 0. The same Wizard101 process and window showed `YOU ARE IDLE` and the fairgrounds sigil prompt. The subsequent source CLI invocation used that exact identity, all three opt-ins, and an isolated data directory. The watchdog requested stop after 25 seconds, and the CLI exited 3 with a `Cancelled` receipt. There was no countdown, visit frame, or action receipt. The command sends input only after the shared control scope and first frame succeed, so this check sent zero game inputs and did not request foreground activation. A separate post-run foreground read found the target was not foreground at that moment.

Evidence is in `.local/fairgrounds-runtime-preflight-01/`, including `windows.json`, `video/result.json`, `review.jpg`, `visit.json`, scheduler admission and cancellation journal, and `focus-after.json`. Native Idle was observed in preflight. Selector entry, close detection on current game pixels, and dismissal/Idle outcomes remain unqualified. Retry once the target is foreground and the fresh frame still shows the sigil. No minigame was selected or played and nothing was installed.

## Connected Bastion capture

The two-second preflight showed the sigil and native Idle. An initial visit
sent no input after Windows declined the foreground request. The next visit
rendered the countdown but withheld X because OCR missed the sigil title.
With the title re-read, a subsequent run sent one X, verified key release,
and captured two unobscured selector frames. Those frames show the selector
open and no Idle banner. The initial selector reader missed `GAME` in the
footer. After a cropped replay and a bounded check for that word's empty
space, the reader recognized the menu and the Conjuration label.

The next visit was queued with the manual focus gate. It writes its waiting
message before scheduling input and does not consume the active visit
budget while waiting. Receipts and original images are under
`.local/conjuration-live-20261120-185126/`, including
`preflight/result.json`, `data-quiet/operations/`, and
`offline-conjuration-selector-verified.trx`. The 190 focused tests at that
checkpoint included the newly retained sigil and selector frames. The
live playable board and native Idle after interaction were pending at that
checkpoint.

The manual-focus visit waited more than two minutes before progressing to the
countdown. A prompt observed near its age limit aged out before dispatch.
The next visit shortened the read, opened the selector and selected
Conjuration with confirmed release. A captured loading splash explained the
first missing instructions read. After the instructions were verified, the
next countdown-controlled visit pressed Play once and captured 12 board
frames. No card input was sent. The owner returned the wizard to Idle, and a
new two-second observation verified the Idle banner at the sigil. The board
capture and observed cleanup are separate receipts.

The original burst measured 2.37 frames per second. Its replacement keeps a
single selected-window stream and a bounded PNG writer. It targets 12 frames
per second for five seconds and records any frames the writer skips. The
current-client throughput has not yet been measured. The newer cleanup path
uses the visible board close control and independently checks the return
before selecting native Idle. Its live outcome remains unverified. All 197
focused native tests passed, including the native-size saved board exit and
the simulated loading-to-instructions and board-dismissal paths. Receipt
`offline-conjuration-burst-verified.trx`.

## Connected integrated visit and gameplay baseline

The first faster run produced 44 frames at 8.72 fps, with zero encoder skips.
The board close revealed a High Scores panel. A follow-up recognized and
closed that panel. Its first Idle attempt opened the options menu but the
visual frame aged out. The owner restored Idle. The standalone check
independently verified it with zero inputs.

After the repairs, one visit from the sigil opened the selector, entered
Conjuration, pressed Play, saved 44 frames at 8.71 fps, then closed the board
and High Scores. Maelstrom opened options, clicked Idle, and independently
observed the Idle banner and sigil. This run sent five Fairgrounds inputs
and two cleanup inputs. It sent zero card flips and established no score,
gold or potion outcome. The frozen earlier gallery replayed the first
44-frame preview in two windows and confirmed 26 face-up observations over
six slots, with zero proposals on the preview phase.

Receipts and images are under `.local/w101-live-games-20261120-193130/`.
See `data-conjuration-integrated/operations/`, `conjuration-integrated.json`
and `conjuration-fast-replay-report-*.json`.

The later pending-Idle repair separates active timing from focus wait and
adds the overlay's Retry Idle action. All 286 focused native checks passed
in `live-pending-idle-clean.trx`, including the simulated ten-minute focus
pause and independent cancellation. The new Retry Idle button still needs
an interactive trial.

## Conjuration no-limit mode

`--no-limit` admits one full Conjuration game without the host's 900-second
deadline. The scheduler still owns the exact game target and retains the
lease until completion or cancellation cleanup. The mode keeps the
opening PNG capture and records later preview timing without saving a PNG
burst for every round. The ordinary Full Game command retains its default
deadline. The result and Idle checks still govern successful completion.

The focused run passed 247 tests. The first full run exposed a race in the
existing cancellation test, which could dispose its registration before the
callback ran. The test now waits for that callback and uses a dedicated
queue-read probe. Scoped whitespace and analyzer checks, the
warnings-as-errors build, and all 4,227 native tests passed on the full rerun.
See `.local/20261122-conjuration-no-limit.trx` and
`.local/20261122-conjuration-no-limit-full-final.trx`.

The first live countdown stopped before sending input. After the owner
rearmed the run, the staged build recorded `timeoutSeconds: 0`, reached
level 5 at 5,624 points, observed a natural result, and verified native Idle
at 12:46:48 p.m. Eastern. The matcher confirmed three complete rounds.
It left slots `14` and `25` face down late in level 4, recorded advancement
without a confirmed clear, and issued zero flips in level 5. The level-five
preview reported zero inspected frames when focus was unavailable. Its
later read recovered after the playable window. The game ended before the
former deadline, so this verifies the live mode and terminal cleanup. The
receipt is `.local/conjuration-no-limit-20261122-123805/no-limit-game.json`.

## Preview-free recovery and three-second countdown

The matcher preserves its preview recovery allowance while waiting for
focus and the resume countdown. After two agreeing face-down board reads,
it can build a plan with no preview artwork and use the existing probe
memory to learn cards. A failed group can yield to further probing once
two fresh reads verify the same board has reset and the score is unchanged.
The planner excludes the rejected combination and keeps untouched slots
available. A late score increase with two visibly cleared peers can request
one more frame for an ambiguous selected slot before ending the match.

The shared visible countdown is three seconds. It still restarts when
focus interrupts it and honors explicit stops.
