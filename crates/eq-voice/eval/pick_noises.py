"""Prints which FSD50K clips the scenes use: group and file.

    python -I pick_noises.py eval.csv
"""

import csv
import sys

VOICES = set(
    "Speech Human_voice Singing Male_singing Female_singing Conversation Chatter Laughter Shout Screaming Crowd Yell".split()
)
GROUPS = {
    "keyboard": {"Computer_keyboard"},
    "fan": {"Mechanical_fan"},
    "gun": {"Gunshot_and_gunfire"},
    "boom": {"Explosion"},
    "steps": {"Walk_and_footsteps", "Run"},
    "whoosh": {"Whoosh_and_swoosh_and_swish"},
    "door": {"Slam", "Knock", "Drawer_open_or_close"},
    "dishes": {"Dishes_and_pots_and_pans", "Cutlery_and_silverware"},
    "music": {"Music"},
}

with open(sys.argv[1]) as f:
    clips = [(row["fname"], set(row["labels"].split(","))) for row in csv.DictReader(f)]
for group, wanted in GROUPS.items():
    names = [name for name, labels in clips if labels & wanted and not labels & VOICES]
    for name in names[:: max(1, len(names) // 110)][:120]:
        print(group, name)
