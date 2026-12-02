"""Regenerate the Rust/Python skeleton_autofill parity corpus (PROP-AUTOFILL-RUST-01).

Writes seeded synthetic traces with tools/skeleton_autofill.py outputs (or errors) to
crates/maelstrom-core/tests/fixtures/autofill-python-oracle.jsonl, which
crates/maelstrom-core/tests/autofill_python_parity.rs replays through the Rust builder.
Cases with withKnowledge=true use KNOWLEDGE below, which the Rust test repeats verbatim.

Usage: python tools/make_autofill_parity_corpus.py [N]   (default 100)
"""

import json
import random
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
from skeleton_autofill import AutofillError, build_patch  # noqa: E402

OUT = ROOT / "crates/maelstrom-core/tests/fixtures/autofill-python-oracle.jsonl"
N = int(sys.argv[1]) if len(sys.argv) > 1 else 100
rng = random.Random(20261202)
KEYS = ["W", "A", "S", "D", "SPACE", "E", "q", "Shift", " W "]
INTENTS = [None] * 4 + ["Jump", "Sprint", " Attack ", "Interact", ""]
PROMPTS = ["", "", "Open Chest", " Talk ", "Press E"]
ENTS = ["Creeper", " creeper ", "Pig", "Unknown Mob", "zombie", ""]
SENSORS = [
    {"factId": "vital.health_ratio", "kind": "bar_gauge", "roiKey": "hud.hearts"},
    {
        "factId": "vital.hunger",
        "kind": "bar_gauge",
        "roiKey": "hud.food",
        "orientation": "vertical",
    },
    {
        "factId": "hud.prompt_text",
        "kind": "ocr_region",
        "roiKey": "hud.actionbar",
        "minConfidence": 0.85,
    },
    {
        "factId": "cue.hit",
        "kind": "audio_cue",
        "roiKey": "audio.main",
        "minConfidence": 0.333333,
    },
    {"factId": "ui.inventory", "kind": "template_match", "roiKey": "ui.inv"},
]
DECKS = [None, "run-a", "run-b", "run-c", " run-a "]
KNOWLEDGE = {
    "entities": [
        {"entityId": "mc.creeper", "displayName": "Creeper", "kind": "enemy"},
        {"entityId": "mc.pig", "displayName": "Pig", "kind": "passive"},
        {"entityId": "mc.zombie", "displayName": "Zombie", "kind": "enemy"},
    ],
    "relationships": [
        {
            "subjectEntityId": "mc.creeper",
            "typeId": "effective_against",
            "objectEntityId": "tool.diamond_sword",
        },
        {
            "subjectEntityId": "mc.creeper",
            "typeId": "drops",
            "objectEntityId": "item.gunpowder",
        },
        {
            "subjectEntityId": "mc.zombie",
            "typeId": "drops",
            "objectEntityId": "item.flesh",
        },
    ],
}


def obs(pos):
    o = {"pose": {"x": pos[0], "y": pos[1], "yaw": 0.0}}
    p = rng.choice(PROMPTS)
    if p:
        o["promptText"] = p
    if rng.random() < 0.3:
        o["entities"] = rng.sample(ENTS, rng.randint(1, 2))
    if rng.random() < 0.25:
        o["sensors"] = [dict(s) for s in rng.sample(SENSORS, rng.randint(1, 2))]
    return o


def sample(t, event, pos):
    s = {"tMs": t, "event": event, "observation": obs(pos)}
    d = rng.choice(DECKS)
    if d is not None:
        s["deckId"] = d
    return s


def trace(i):
    t, pos, samples = 0, [0.0, 0.0], []
    for _ in range(rng.randint(2, 9)):
        t += rng.randint(50, 400)
        kind = rng.random()
        intent = rng.choice(INTENTS)
        if kind < 0.55:
            key = rng.choice(KEYS)
            ev = {"type": "keyDown", "token": key}
            if intent is not None:
                ev["intent"] = intent
            samples.append(sample(t, ev, list(pos)))
            t += rng.randint(50, 600)
            if rng.random() < 0.6:
                pos[0] += rng.choice([0.0, 0.5, 3.0])
            up = {
                "type": "keyUp",
                "token": key if rng.random() < 0.9 else rng.choice(KEYS),
            }
            if rng.random() < 0.15 and intent is not None:
                up["intent"] = intent
            samples.append(sample(t, up, list(pos)))
        else:
            ev = {"type": rng.choice(["mouseClick", "mouseDown", "mouseUp"])}
            if rng.random() < 0.8:
                ev["button"] = rng.choice([1, 2, 3, 4])
            else:
                ev["token"] = rng.choice(["MOUSE_LEFT", "mouse_x1"])
            if intent is not None:
                ev["intent"] = intent
            samples.append(sample(t, ev, list(pos)))
    # Rare schema violations, to compare error behavior.
    r = rng.random()
    if r < 0.03:
        samples[0]["event"]["type"] = "scroll"
    elif r < 0.06:
        samples[-1]["observation"]["sensors"] = [
            {"factId": "x", "kind": "laser", "roiKey": "r"}
        ]
    elif r < 0.08:
        samples[0]["event"].pop("token", None)
        samples[0]["event"]["type"] = "keyDown"
    return {
        "schemaVersion": 1,
        "gameId": "minecraft",
        "packRevision": "mc-demo-v1",
        "session": f"gen-{i}",
        "samples": samples,
    }


with open(OUT, "w", encoding="utf-8", newline=chr(10)) as fh:
    errs = 0
    for i in range(N):
        tr = trace(i)
        know = KNOWLEDGE if i % 2 == 0 else None
        mino = 1 if i % 5 == 0 else 2
        try:
            out = build_patch(tr, know, mino)
        except AutofillError as e:
            out = {"error": str(e)}
            errs += 1
        fh.write(
            json.dumps(
                {
                    "trace": tr,
                    "withKnowledge": know is not None,
                    "minOccurrences": mino,
                    "python": out,
                },
                sort_keys=True,
                separators=(",", ":"),
            )
            + chr(10)
        )
print(N, "cases,", errs, "python errors")
