# Native Dueling Diego

The Fairgrounds CLI accepts `--play-dueling-diego <pack.json>`. The visit
verifies the instruction panel and active board, uses the existing countdown
and input owner, and checks native Idle after closing the result. The local
pack contains recorded sprite crops pinned with their SHA-256 digests. This
pass uses the 2544 × 1372 captured window layout.

The native C# player reads the cape and a reduced arena crop from the same
REAL capture. It tracks an approaching opponent across fresh frames and can start
the attack up to 115 ms ahead of its estimated reach. The window is a
provisional lead for testing. The game uses A for high, S for middle and D
for low. The player aims low against a recognized high shield and high
against a low shield. For a regular opponent with no recognized guard, it
uses two middle attacks before trying the high and low alternatives.
The recorded captain fight used repeated middle attacks and cleared the
stage. The existing capture, observation and cleanup services remain in
the visit.

A recognized barrel can trigger a forward jump. Maelstrom holds the next
jump until a grounded observation or verified landing. The result reader
checks two observations of Rewards or High Scores with a verified dismissal
control. Final score is optional, and a natural result can be a defeat.

## First live run

The input receipts show 51 forward pulses and zero attacks. The arena
still images show green opponents and a visible score of 10 as the wizard
loses the remaining hearts. The visit verified High Scores, closed the
game and returned to native Idle. Its receipt is under
`.local/diego-native-full-20261125/run-042034/game.json`.

The correction also finds green bodies when their animation does not match
the saved poses. The offline regression checks two missed opponents from
that attempt, while the approach test checks early dispatch, receding motion
and delayed sample rejection. The focused suite passed 305 tests.

## Attack timing retry

The second live attempt dispatched 57 stabs and reached a visible 54
points. The client host log reported 64 after defeat. The sampled arena
shows a landed stab, a fallen opponent, and a jump over the opening barrel.
Two jumps were dispatched and the strict landing verifier recorded zero
confirmations. Idle was verified again.

Attack capture-to-key-down medians were 69.4–69.7 ms across the three
heights. The guided recording's first captain fight had repeated middle
attack starts mostly about 1.1–1.7 seconds apart, including periods of
repositioning. Those player intervals do not establish the game's attack
cooldown.

The purple result background sometimes produced a cape-shaped false
positive. A replay regression now requires the calibrated arena borders
before further gameplay dispatch and accepts the second stage's border.
When a threat approaches, the player shortens movement so it can reassess
before the target reaches stab range.

## Height calibration and captain attempt

The third native run reached the first captain at 93 with three hearts.
It dispatched five barrel jumps, one bat-targeted middle stab and three
mid stabs with a positively identified captain. Other captain frames
fell back to the regular enemy classification. The run lost at 93,
verified the Rewards panel and restored native Idle. The match did not
establish a successful hit on a bat or a captain defeat. See
`.local/diego-native-full-20261125/run-043343/game.json`.

The guided replay's first continuous Right hold was 40.491 seconds, with
attacks and jumps during the hold. Representative bat stabs held A for
126 ms and S for 147 ms. The opening captain stabs started at 49.993,
51.198, 52.437 and 53.639 seconds. Their three intervals were 1.205,
1.239 and 1.202 seconds. The play loop used these attack durations and
intervals as starting points before testing the separate sword-lift cue.
It releases sustained Right
when its clear-lane observation expires, the arena changes or a nearby
threat appears. Timing receipts now record frame delivery, recognition
and key-down individually.

## Timed movement and reaction measurements

The fourth native run sent a high stab at the opening bat. The arena
still images show the bat with zero points, then an empty lane with
four points and shortly afterward ten points. The images do not show
contact, and the player reported that the bat was missed. This run showed 30
points before defeat and returned to Idle. Its opening differed from
the earlier captain run.

Across 118 dispatched actions, the median was 47.0 ms from capture to
the borrower, 32.4 ms through recognition, and 0.7 ms from recognition
to key-down. Median total was 82.4 ms and its 95th percentile was
94.2 ms. Those are measurements of Maelstrom's path to the key-down
receipt. Game animation and hit registration follow it. See
`.local/diego-native-full-20261125/run-044228/game.json`.

Diego now borrows the REAL frame and resizes only the arena crop for
threat detection. The pose reading and arena crop share a capture
timestamp. The result still uses the existing wide capture when
the arena becomes unavailable.

Forward is now a maintained key with its own observations and release
receipt under the visit's input owner. A stab or jump can run while
Right stays held. After clearing one barrel, the player can release
Right when a separate barrel approaches before landing. Focus loss, a
missing arena and stale observations release the key. The student
still has a replay-derived minimum stab interval plus fresh distance,
pose and guard checks. Animation-driven swing recovery remains open.

The maintained-key live run held Right for 27.804 seconds in its
longest uninterrupted stretch and 52.336 seconds total across five
holds. It reached the captain at 77 points, verified the natural
result and returned to Idle. The optimized capture path measured
41.8 ms median and 49.6 ms at the 95th percentile over 26 dispatched
actions. The capture delivery, recognizer and input medians were
13.4 ms, 27.5 ms and 0.7 ms, respectively. No bat hit is confirmed.
See `.local/diego-native-full-20261125/run-045119/game.json`.

## Captain contact and sword lift

The guided replay shows a distinct transition from the blade held in
front to the start of the overhead lift. The captured guard/lift pairs
included adjacent `guard-012`/`guard-013` and
`guard-029`/`guard-030` views. The latter pair is withheld from the
sprite examples. In the next live test the wizard lost at 64 before
reaching the captain and returned to Idle. The sword cue remains
qualified only in replay.

Aligning decoded frame times with the recorded capture timestamps
put the visible start of four sword lifts about 96–179 ms after the
owner's mid key-down. The current captain policy instead waits for
34 ms of observed close contact while the captain is guarding.
It issues one mid stab per approach, rearms after separation,
and rejects stale contact. The 129 ms hold is the key-down
duration. It does not establish the game's strike latency.

The bat policy estimates a longer interception lead and maps the
observed low, middle, and high approaches to D, S, and A. A short
low-bat capture from a native game supplemented the guided examples.
The gobbler policy ignores the downed silhouette and permits one
observed yellow hit flash per dispatched stab. After three spaced
hit observations on the same tracked opponent it stops stabbing.
This is separate from a key-down count. Live outcome qualification
still needs a continuous replay of the strike and hit evidence.

## Combined live attempt

The combined changes reached the captain at a visible score of 77
with two hearts. The player dispatched two contact-triggered mid
stabs, four bat-targeted stabs and one barrel jump. The run ended
in defeat and verified Native Idle. The input and frame evidence does not verify a bat hit
or a successful captain stab. Median capture-to-key-down was
45.9 ms over 22 accepted inputs. The best native score in this
series remains 93. See `.local/diego-native-full-20261125/run-050557/game.json`.

The complete native suite passed 4,898 tests with the replay
fixtures enabled. Scoped formatter and analyzer checks passed.

## Swing evidence and timing

The next native attempt ended before the captain and restored Idle.
The host log reported 74. The new frame samples showed the same low
bat remaining in the combat lane through four separate low stabs.
Its approach damaged Diego and the local score remained at 41
during the sampled exchange. A brief gap in matching its wings had
been treated as another bat. See
`.local/diego-native-full-20261125/run-051402/game.json` and its
operation directory's `diego-swing-review.png`.

The recorded player's high and middle bat stabs show hit flashes
around 400 ms after key-down. The flying targets moved roughly
75 reduced pixels during that interval. The native policy now uses
that observed interval plus its measured input delay when projecting
the approach. A carried red heart confirmed by an outlined wing gives
a stable position and height across wing poses. The tracker keeps a
dispatched stab attached to the same approaching bat through brief
gaps. Swing evidence remains capped at 24 frames per target class and
is written after the live loop releases its keys.

The guided replay also contains repeated captain hits while Right
stayed held. The policy can now use a newly observed sword-lift cycle
to rearm without requiring a retreat. It starts with the replay's
approximately 1.2-second lift interval and updates from repeat
observations. The sword-cycle behavior remains unqualified live
until a run reaches the captain with the new policy.

The carried-heart retry landed visible high, middle, and low bat
hits. It reached the captain with three hearts and a visible 74
points. Four middle stabs produced close-range hit flashes about
378–437 ms after key-down. The visit still ended in defeat at 74 and
restored Idle. The first two captain stabs were 1.206 seconds apart,
followed by 2.933- and 2.000-second gaps. Those gaps motivated a
fallback that uses an observed hit and fresh contact to time the
following stab when the blade-lift cue drops out. The retry receipt
and review frames are under
`.local/diego-native-full-20261125/run-052052`.

## First native captain clear

The hit-assisted retry sent five middle stabs at 1.189–1.244 second
intervals and registered five close-range hit signals. The captain
fell at a visible 158, and the ship deck appeared with all three
hearts. Native stage-two entry is visually verified. The game later
ended at 164 and the visit restored Idle. The live receipt and
frames are under `.local/diego-native-full-20261125/run-052557`.

On the deck, the full-body templates missed their shielded goblin.
The short shield cutouts match the shield independently of arm and
leg positions. They distinguish high and low shields on the held-out
deck frames. A temporarily covered shield withholds a generic stab
against the same nearby opponent until a fresh stance is available.

The shield-aware build passed 317 focused native tests, including
the held-out deck frames. Two live repeats reached the captain
with lower scores and ended at 62 and 72. Each recorded one
captain hit before losing, so the shield changes remain qualified
in replay only. Both visits verified Idle. The repeat receipts
are under `.local/diego-native-full-20261125/run-053237` and
`.local/diego-native-full-20261125/run-053432`.

## Recovering a missed captain swing window

A previous hit kept its predicted timestamp even after that window
expired. The policy therefore ignored a newer sword lift and could
stay disarmed even after a fresh approach. It now retires expired
predictions and accepts a fresh lift or a confirmed re-entry into
contact. Two regression checks exercise these recovery paths. The
native receipt also records the captain's observed range, lift,
sparks and strike eligibility to distinguish missed cues from held
input on future runs.

The repair passed 319 focused native checks and recovered a strike in a
live attempt. After the first close-range flash, the second stab at
1.255 seconds produced no observed flash. A new lift at 2.284 seconds
opened the later window, and the stab at 3.561 seconds produced a
visible flash 373 ms later. The run ended at 62 and returned Wizard101
to verified Idle. This establishes a recovery from the stale
prediction. It does not repeat the captain clear. See
`.local/diego-native-full-20261125/run-053957/game.json`.

The same trace identified a range problem with the missed second
stab. The captain's leading edge moved from 170 to 180 reduced
pixels before it was dispatched and then reached 205 during the
swing. The two successful stabs began at 169 and 171 with the
captain approaching. The timing policy now requires either closer
contact or a recent closing observation before a marginal-range
stab can use its timing window.

The comparison run with the previous build showed the same miss
at x181 while the captain moved out to x208. It ended at 97. The
closing-range build passed 320 focused checks, cleared the captain
with five close stabs and reached the ship deck at a visible 176.
It progressed to a visible 181 before defeat and restored verified
Idle. A new ranged enemy and an arrow approaching Diego appear in
the final two arena frames. The run did not send a shield-class
stab, so the deck shield response remains qualified offline only.
See `.local/diego-native-full-20261125/run-060052/game.json`
and the operation directory's arena frames 048 and 053–054.

## Ship-deck ranged enemy

The final deck frames show a small bow-wielding enemy and a low,
leftward arrow. The local deck pack adds one sprite crop for each
from frame 054. These two detectors require the observed sky and
deck colors, and the arrow search stays in the recorded projectile
lane. The tracker needs two recent, aligned observations with
closing motion before proposing a jump. It waits for the existing
landing check before another jump and keeps arrow dodges separate
from the between-barrels pause. The receipt records arrow
observations and saves frames near a jump or archer stab.

The replay includes the recorded projectile, a preceding frame
without the arrow, and a copy of the recorded crop shifted to a
different position in that preceding frame. The shift exercises
recognition across the lane. It does not establish a live arrow
speed or an observed damage avoidance outcome.

The first live deck-pack attempt ended at the captain with a client
log score of 86 and returned to Idle. Its six yellow flashes did
not all have the same follow-through. Three were followed by sustained
outward movement. In the other three, the captain's leading edge
reached about x170 from a pre-flash x164–167 and then fell back into
contact. The first four nonterminal flashes in the successful
181-point run carried the leading edge out to x182–185. This makes
post-flash recoil a candidate cue for accepting damage, separate
from the yellow flash itself. The trace does not expose the
captain's health. See `.local/diego-native-full-20261125/run-062449/game.json`
and `.local/diego-native-full-20261125/run-060052/game.json`.

The unchanged repeat ended at 70 and verified Idle. It showed four
flashes with sustained outward motion and three with little recoil.
Neither live run reached the ship deck, so the new arrow response
remains qualified only in replay. All 4,905 native tests passed with
the captured and shifted-arrow fixtures. The repeat is under
`.local/diego-native-full-20261125/run-062652`.

## Captain recoil and guarded contact

A captain strike now records the flash separately from recoil.
The follow-up cadence requires two fresh observations at least
11 reduced pixels beyond the captain's pre-flash position. A
flash with little recoil can lead to at most two brief backsteps
under the existing input lease. The player has to observe
separation and close again before rearming from contact. It can
also continue using a fresh sword-lift cue.

The retrospective checks find 4 recoil cues from 5 flashes in
the 181-point clear, 3 from 6 in the 86-point loss, and 4 from 7
in the 70-point loss. The terminal strike in the clear is
established by the captain falling and the arena changing. The
recoil count measures the frame cue and does not read health or
infer damage amounts.

The first live recoil-aware attempt repeated the captain clear,
reached the ship deck, and finished with a host result of 163 and
verified Idle. The trace recorded five captain flashes and four
sustained outward cues. Two backsteps fired during the terminal
fall. The replay now checks that leftward collapse cannot trigger
a reset from the last flash.

Eight ship-arrow detections were recorded. None led to a jump.
Two detections 134 ms apart moved from x278 to x237, putting the
projectile about 297 ms from the approach threshold at the measured
speed. The next detection was 205 ms later, outside the track's
freshness window. The new 310 ms prediction horizon admits that
first valid pair while still requiring two aligned and closing
observations. The fixture verifies when a jump becomes eligible,
independently of the live animation and heart count.
See `.local/diego-native-full-20261125/run-064113/game.json`.

Scoped formatting and analyzer checks passed. The Release build
ran 326 focused tests with warnings treated as errors.
See `.local/diego-native-full-20261125/diego-native-projectile-live-window.trx`.

## First live counter-stabs against a deck shield

The follow-up reached the deck again and dispatched five
shield-specific stabs: two high against a low shield and three
low against a high shield. The visible score stayed at 171
while Diego fell from two hearts to one and then lost.
No arrow was detected in that attempt, so the new prediction
window still needs a live avoidance check.

Swing frames 039–043 show the first high stab extending while
the shield remains low. Frames 044–047 and 054–058 show that
the high shield drops into the low strike lane before the
strike completes. Frame 058 shows a flash at the low shield.
The two low stabs launched from observations at x189 and x188.
This is evidence for tracking guard changes through the full
strike, in addition to selecting a height from the initial pose.
It does not establish the exact damage frame or the enemy's
remaining health.

The visit exited with code 0 and verified native Idle.
See `.local/diego-native-full-20261125/run-064627/game.json`
and the operation directory's swing frames 039–060 and arena
frames 052–056.

## Close-range guard recheck

In the saved 171-point run, the high guard was visible at the
decision frame for a low stab. The low guard was visible 139 ms
later, about 95 ms after the observed key-down. The refreshed
counter waits for the recognized guard to remain stable for at
least 90 ms with fresh observations, then admits a strike inside
x170 while the guard is holding position or closing. A missing
or changed guard resets that stability window. The reach limit is
a candidate calibration from the missed long-range attempts.

The saved sequence rejects the earlier low stab and selects a
high proposal once the low guard is stable and within reach.
That counterfactual verifies the proposed action from the same
frames. It cannot establish how the opponent would respond.
The live receipt also records guard position, pose and strike
eligibility, so timing can be compared independently of dispatch.
All 328 focused tests and scoped formatter and analyzer checks passed.
See `.local/diego-native-full-20261125/diego-native-shield-contact-final.trx`.

The first live attempt with this build ended at the captain.
The client-log score candidate was 69. Two captain stabs produced
visible flashes with no sustained recoil in the trace before defeat.
The visit verified native Idle. The ship guard did not appear in this
run. See `.local/diego-native-full-20261125/run-070052/game.json`.

A repeat ended at the captain with a client-log candidate of 89
and verified Idle. It recorded four flashes and one sustained
recoil. The first two captain stabs began at x166 and x164, so the
remaining variation cannot be explained by approach distance alone.
See `.local/diego-native-full-20261125/run-070235/game.json`.

The third attempt reached the ship deck and finished at a new
recorded best of 197. All eleven shield-specific stabs began from
fresh observations at x167–170. Frame 055 shows a flash on the
first upright guard, frame 056 shows it fallen at a visible score
of 173, and frame 057 shows the next guard. Frame 062 shows the
second guard fallen at 183, followed by a clear lane at 196 and a
third guard. That encounter ended the run. No projectile was
detected in this attempt. The operation exited with code 0 and
verified native Idle. See
`.local/diego-native-full-20261125/run-070445/game.json`
and arena frames 054–067 in the operation directory.

## Guard recognition through a brief dropout and a fall

The 197-point run contained three generic stabs on the ship deck.
The first came 322 ms after the last shield observation, with the
same body one pixel from its tracked position. The other two
targeted fallen silhouettes at x114 on the trailing side of Diego.
Each fall was visible in the arena frames and the fight moved on
to a new guard. These dispatches occupied input and advanced the
attack recovery clock.

The player now keeps a close, unidentified body associated with
its last verified guard for up to 450 ms. The matching rule for
fallen deck opponents also recognizes the near-square silhouette
behind Diego. These checks withhold a generic stab while the guard
is obscured or already down. They use the existing capture and
input owner.

Replay verifies the three old generic stabs are withheld by the
revised rules and still recognizes the third standing shield.
Formatting and analyzer checks passed, along with all 329 focused
native tests. See
`.local/diego-native-full-20261125/diego-native-guard-continuity.trx`.

The first live follow-up defeated a ship guard, scored 174 on
the visible board, and returned to verified Idle with exit code 0.
The second guard ended the run. The receipt showed one remaining
generic stab during the first guard's fall. The green silhouette
was at x115, with its top at y167, but was only 39 pixels wide
because it overlapped Diego. The fallen-guard rule now allows for
that width while still requiring the short silhouette to be behind
Diego on the deck. Frame 057 shows the fallen guard. Frame 059
shows the next guard approaching upright.
See `.local/diego-native-full-20261125/run-071949/game.json`.

The next live run reached a visible 162 and verified Idle.
Its ship-deck portion contained three high stabs against verified
low guards and no generic stabs. It ended at the first ship guard,
so it did not repeat the observed fall. See
`.local/diego-native-full-20261125/run-072342/game.json`.

## Heart evidence from the gameplay frame

Replaying the 197-point run confirmed three hearts at deck entry,
two by frame 054, and one by frame 059. The 174-point run also entered
the deck with three and dropped to two during its first guard.
The reduced arena image already used for combat contains the
three heart slots. The new reader samples their color and the
footer anchors in that image, requires two fresh agreeing readings
to log a change, and leaves an obscured or inconsistent footer
unknown. It provides a timestamped outcome in the receipt without
changing combat decisions.

The saved arena tests recognize three, two and one hearts, and
return unknown when a footer anchor is covered. All 331 focused
native tests and scoped formatting and analyzer checks passed.
See `.local/diego-native-full-20261125/diego-native-arena-hearts.trx`.

The first heart-logging run verified a live projectile dodge.
The jump was dispatched 46 ms after recognizing the arrow closing
from x246 to x209. Swing frames 024–027 show Diego lift off and
the projectile pass below him. The heart receipt and images both
keep him at two hearts through that pass. A later arrow was visible
close to Diego when the heart count fell from two to one. A second
jump was dispatched from x141, substantially later in the approach.
The run ended at a visible 147 and verified Idle with exit code 0.
See `.local/diego-native-full-20261125/run-072650/game.json`.

## Earlier counter after a verified guard change

The 162-point run had a stable high guard in reach about 620 ms
after a high stab was dispatched against a low guard. The common
950 ms attack interval withheld the opposite counter while it was
available. The revised player can take a fresh opposite opening
after 600 ms. It still requires the field-tested reach and stability
checks, and keeps the normal interval for repeated attacks against
the same pose. The earlier interval is a candidate based on the
captured attack sequence and requires live review.

All 332 focused native tests and scoped formatting and analyzer
checks passed. The saved 162-point trace supplies the earlier
counter fixture, along with checks that the same guard and the
pre-recovery part of the prior swing still withhold an attack.
See `.local/diego-native-full-20261125/diego-native-early-shield.trx`.

The live follow-up reached the deck at a final score of 154.
It encountered the archer before any shield guard. The two arrow
observations came 1.394 seconds apart, so neither qualified as
closing motion for a jump. The heart receipt recorded the loss
from two to one while the archer was active. This attempt left the
earlier shield counter checked in replay and identified a second
projectile gap for live verification. It exited with code 0 and
verified native Idle. See
`.local/diego-native-full-20261125/run-072953/game.json`.

The full native suite then passed all 4,916 tests on the same build.
See `.local/diego-native-full-20261125/diego-native-guard-heart-full.trx`.

## Projectile outline against the moving railing

Both the successful dodge and the later missed shots show the
arrow crossing different colors of the railing. The original
template includes some of that background. The native detector now
also looks for the pale arrowhead, paired dark shaft edges, and
gold fletching in the observed lane. It borrows the same decoded
arena pixels and admits an outline hit when no nearby template hit
already covers it. The existing approach rule still needs two
recent closing observations. Receipts mark which observations came
through the outline check.

With the arrow template absent, replay recovered the projectile
in two consecutive saved dodge frames and the arrow against the
railing in frame 048 of the 154-point run. It rejected the empty
railing in frame 046. The first two detections also satisfied the
existing closing-motion check. All 333 focused tests and scoped
formatting and analyzer checks passed. See
`.local/diego-native-full-20261125/diego-native-arrow-outline.trx`.

The first two live attempts ended before the deck, with client-log
score candidates of 81 and 48. The first ended at the captain.
The second recorded two heart losses across grouped barrels.
Its middle-barrel follow-up was proposed at x135 after the heart
count had already dropped. Both visits returned to verified Idle.
See `.local/diego-native-full-20261125/run-074030/game.json` and
`.local/diego-native-full-20261125/run-074218/game.json`.

A third attempt reached a shield guard on the ship deck and
finished at a visible 147. A fourth ended at the captain.
Neither produced a live arrow observation, and both verified Idle.
See `.local/diego-native-full-20261125/run-074345/game.json` and
`.local/diego-native-full-20261125/run-074545/game.json`.

## Confirming landings after actual jump dispatch

The play loop started collecting landing observations as soon as
it proposed a jump. The key was dispatched later. When the landing
reader received that list, a frame taken before key-down caused it
to reject verification, even when later frames showed a full jump.
The standalone opening jump had already excluded pre-key samples.
Gameplay now verifies from the first capture after actual key-down
and still checks the visit binding, frame sequence, airborne pose
and consecutive distinct ground frames. This applies to arrows and
barrels without changing their launch thresholds.

The regression includes frames captured between the proposed jump
and dispatched key. It verifies the landing and still rejects a
frame from a different visit. All 334 focused tests and scoped
formatting and analyzer checks passed. See
`.local/diego-native-full-20261125/diego-native-land-after-key-final.trx`.

The first live attempt with the landing change ended at the captain
and verified Idle. No jump was dispatched on that layout. The
client-log score candidate was 58. See
`.local/diego-native-full-20261125/run-075001/game.json`.

The repeat dispatched twelve barrel jumps and verified twelve
landings in normal gameplay. Diego still lost hearts on two of
the barrel sections, so a confirmed landing does not by itself
prove obstacle clearance. The run passed the captain, reached a
deck shield at a visible 163, finished naturally and verified Idle.
There was no live arrow observation to qualify the new outline
check. See `.local/diego-native-full-20261125/run-075154/game.json`.

The full native suite passed all 4,918 tests on the same build. See
`.local/diego-native-full-20261125/diego-native-outline-landing-full.trx`.

## Releasing forward between separated barrels

Frame 015 of the 163-point run shows Diego airborne over the first
barrel with the next about 117 reduced pixels farther right. By frame
016, the next barrel was already approaching and the HUD showed one
fewer heart. The existing pause waited for the first detection to
drop away or the nearest detection to jump to a new position.

The player now checks the spacing while the first barrel remains
visible beneath airborne Diego. If the next barrel is separated and
approaching, it releases forward until landing. The close pair in
frame 024 of the 48-point run does not trigger this earlier release.
Receipts include the two leading barrel positions and the hold state
alongside the heart readings. The early release is a candidate
calibration and does not imply clearance.

The focused replay recognizes the spaced and compact layouts
from their saved arena frames. All 335 focused native tests and
scoped formatting and analyzer checks passed. See
`.local/diego-native-full-20261125/diego-native-spaced-barrels.trx`.

The first live test recorded the separated pair at x121 and x247.
Right released 44 ms later and resumed after landing. Diego still
lost a heart on that jump, and a different group also cost a heart.
The game verified 15 landings and reached a visible 178 on the ship
deck before the natural result. The same run confirmed the outline
detector live. It supplied 20 of the 26 arrow observations and the
launch cue for jumps at x233 and x236. Swing frames 029–033 and
044–048 show arrows passing under Diego with the heart counts steady
at three and one, respectively. The game returned to verified Idle.
See `.local/diego-native-full-20261125/run-075927/game.json`.

## Fresh arrow close to an identified archer

In that run, one close projectile was first seen at x158. The second
frame confirmed closing motion at x139, but Diego lost a heart
before he could clear the shot. The candidate rule now accepts the
first full outline in the x155–205 band when a recognized archer is
just behind it and the previous projectile sample is absent or old.
Shots outside that observation band still use the two-frame rule.
The receipt identifies this earlier launch cue separately.

The first run with that rule reached a shield guard and verified
Idle at the natural result. The client-log score candidate was 163.
No arrow appeared. The focused suite passed 336 tests, including a
close outline with an identified archer and checks that a missing
archer, a stationary outline, or a shot already too close do not
trigger that response. See
`.local/diego-native-full-20261125/run-080357/game.json` and
`.local/diego-native-full-20261125/diego-native-close-arrow.trx`.

## Letting the lead barrel pass farther

The 178-point barrel trace also showed the first body was still
under Diego when forward was initially released at x121. By the
landing, the observed spacing put the trailing edge near his feet.
The revised release waits for the first barrel's trailing edge to
reach x136 or closer to the left while the next barrel is still
approaching. The x94 and x220 pair in the live trace provides a
candidate geometry for this later release.

The first run with the later threshold verified six landings and
kept all three hearts through the lower deck. Its recorded hold
used the existing follow-up rule after the first barrel disappeared.
The changed threshold is therefore still a candidate. The run
finished at 153 and returned to verified Idle. See
`.local/diego-native-full-20261125/run-080706/game.json`.

## Recognizing the archer during a close shot

The same 153-point run still dropped two hearts during close archer
shots. Full arrow outlines were present, but the bowman's shooting
pose did not match the archer template. The close-shot check now
looks for the separated red cap and tunic and the gold face between
them, behind the already recognized arrow. This second recognition
path is only used to corroborate a close projectile and does not
authorize an archer stab by itself.

The saved firing pose supplies both the arrow outline and archer
cues. Covering the cap in the saved frame prevents the corroboration.
All 337 focused native tests and scoped formatting and analyzer
checks passed. See
`.local/diego-native-full-20261125/diego-native-close-archer-pose.trx`.

## Live barrel clear and earlier shield dispatch

The final live run retained all three hearts through nine barrel
jumps. The first hold on a separated pair began with the lead at
x90 and the next at x213. The first heart loss came at 53.516 seconds,
after the last lower-deck barrel landing. The run also verified one
arrow-jump landing, for ten total. This is a verified clear on one
layout.

On the ship deck it used the two-observation arrow cue. There
was no qualifying close-shot event. Against the shield guard it
made two opposite-height counters 658 and 660 ms after the prior
stabs. That verifies earlier live dispatch. The guard ended the run
at 166, so it does not verify damage from those counters. The game
returned to verified Idle with exit code 0. See
`.local/diego-native-full-20261125/run-081133/game.json`.

All 4,921 native tests passed on the same build. See
`.local/diego-native-full-20261125/diego-native-spaced-and-archer-full.trx`.

## Keeping room to react to the bow

The 172-point follow-up verified Idle and recorded a far-arrow
dodge. The next export showed Diego pressed up to the archer just
before the arrow appeared at x147. That was already outside the
calibrated early-jump band. A stab did not stop the archer from
releasing the shot. See
`.local/diego-native-full-20261125/run-081714/game.json`, swing
frames 035–039.

The archer's cap, face and tunic are now checked on the ship deck
before the first projectile. A confirmed archer inside the outer
strike range releases forward to preserve a reaction gap. The
existing attack and jump ownership still applies. The archer
receipt records the recognized position and whether forward was
released for range. The hold distance is a candidate based on the
recorded fight.

The November 25 focused suite passed all 338 tests for this
build. The saved pre-shot frame recognizes the archer before the
arrow and keeps the standing shield guard distinct. See
`.local/diego-native-full-20261125/diego-native-archer-range.trx`.

The hold now survives a missed archer frame for up to 160 ms
from the last confirmed observation. A different opponent or a
move out of strike range clears it immediately. Focus changes and
unavailable arena frames discard the old hold. The receipt identifies
whether the hold continued between archer observations.

The November 26 focused suite passed all 381 tests, including a
brief lost detection, an expired hold, a replacement guard and a
cleared observation context. Formatting and analyzer checks also
passed. See
`.local/diego-native-full-20261125/diego-native-archer-range-continuity-20261126.trx`.

A read-only check showed Wizard101 Idle at the Mini Game Sigil
behind a system updater. Windows declined the request to bring the
game forward. A later check showed recent desktop input and another
window in front, so there was no live run on this build.

The full native suite passed all 5,090 tests on November 26.
See `.local/diego-native-full-20261125/diego-native-archer-range-full-20261126.trx`.

### Rust game-pack control parity, November 26

At `927f0a0b`, `DiegoCue::Jump` maps to W and `DiegoCue::Block` maps to
Space in `crates/maelstrom-w101/src/w101_game_pack.rs`. Native Diego uses
Space to jump. `W101-DIEGO-OPENING-JUMP-01.md` records the dispatched key
and a subsequent airborne pose. Block has no equivalent qualification here.
The Rust pack test supplies its own cue sequence and checks emitted key events.
It cannot detect this disagreement with the game. Keep live Diego on the
existing native input owner. For Rust integration, pass semantic cues from
observations to that owner and replay the recorded jump through the binding
before qualifying it. Preserve held forward across unrelated observations.

The Rust pack now maps Jump to Space and rejects any Diego cue sequence
containing Block. Rejection clears previously queued Diego cues. The wrapped
runner waits for the arena to be visible before emitting a cue and keeps the
visit active after the last cue, including beyond the old two-minute limit.
The shared wrapper observes the result screen and its dismissal to complete
the visit. The offline test exercises those transitions with synthetic scene
signals. All 168 W101 Rust library tests passed. The live evidence for Space
remains the native opening-jump receipt; Rust-to-live parity is still pending.
