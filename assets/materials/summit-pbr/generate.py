#!/usr/bin/env python3
"""Clean-room PBR material rules for the three stock Summit Rumble arenas (SUMMIT1.SIT, SUMMIT2.SIT, SUMMIT3.SIT).

The arenas are nearly all terrain, so this pack is scalar terrain rules only, with no maps:

- SUMMIT1, the indoor stadium: a packed dirt floor inside cast concrete walls. Its lighting gantries, wall panels,
  vents and crowd are model textures (ARENAHI1 to ARENAHI4) and live in stock-track-shared-pbr.
- SUMMIT2, the open bowl: sun-baked cracked dirt, dark concrete ramps and walls, steel ramp decks gone to rust, and
  a little grass. The decks carry printed artwork, so their relief is kept low (no bumps that follow the print).
- SUMMIT3, the hill country: tundra grass, bare rocky hillsides and the painted walls of the arena pen.

    python3 assets/materials/summit-pbr/generate.py
"""

import json
import os

HERE = os.path.dirname(os.path.abspath(__file__))


def terrain(track, kind, preset, note, **layer):
    out = {"name": f"{track} terrain ({kind}): {note}", "target": {"scope": "terrain", "track": track, "surfaceKind": kind},
           "layer": {"preset": preset}}
    out["layer"].update(layer)
    return out


def manifest():
    rules = [
        # SUMMIT1: indoor, so rain never falls on it; wet values matter only to the rare wet-weather override.
        terrain("SUMMIT1", "cement", "concrete", "cast concrete arena walls", roughness=0.8, normalStrength=0.8,
                wetRoughness=0.4, wetDarken=0.25),
        terrain("SUMMIT1", "dirt", "dirt", "packed arena dirt", roughness=0.9, normalStrength=1.1, wetRoughness=0.34,
                wetDarken=0.36),
        terrain("SUMMIT1", "default", "dirt", "packed arena dirt", roughness=0.9, normalStrength=1.1, wetRoughness=0.34,
                wetDarken=0.36),
        # SUMMIT2
        terrain("SUMMIT2", "cement", "concrete", "dark concrete ramps and walls", roughness=0.78, normalStrength=0.85,
                wetRoughness=0.36, wetDarken=0.26),
        terrain("SUMMIT2", "dirt", "dirt", "sun-baked cracked dirt", roughness=0.93, normalStrength=1.2, wetRoughness=0.36,
                wetDarken=0.34),
        terrain("SUMMIT2", "default", "dirt", "sun-baked cracked dirt", roughness=0.93, normalStrength=1.2,
                wetRoughness=0.36, wetDarken=0.34),
        terrain("SUMMIT2", "grass", "grass", "dry grass", roughness=0.9, normalStrength=0.8, wetRoughness=0.52,
                wetDarken=0.2),
        terrain("SUMMIT2", "metal", "rusted-metal", "rusted steel ramp decks, printed face kept flat", roughness=0.7,
                metallic=0.45, normalStrength=0.4, wetRoughness=0.3, wetDarken=0.22),
        # SUMMIT3
        terrain("SUMMIT3", "cement", "concrete", "painted concrete pen walls", roughness=0.72, normalStrength=0.6,
                wetRoughness=0.32, wetDarken=0.22),
        terrain("SUMMIT3", "default", "dirt", "dry hillside soil", roughness=0.9, normalStrength=1.0, wetRoughness=0.34,
                wetDarken=0.34),
        terrain("SUMMIT3", "grass", "grass", "tundra grass", roughness=0.9, normalStrength=0.85, wetRoughness=0.5,
                wetDarken=0.22),
        terrain("SUMMIT3", "rock", "rock", "bare rocky hillside", roughness=0.86, normalStrength=1.2, wetRoughness=0.36,
                wetDarken=0.3),
    ]
    out = {
        "format": "omc-material-layer",
        "version": 1,
        "name": "Summit Rumble Clean-Room PBR Layer",
        "author": "OpenMetalCrush",
        "description": "Original clean-room PBR material layer for the three stock Summit Rumble arenas: scalar terrain "
        "rules for the stadium's packed dirt and concrete walls, the open bowl's cracked dirt, concrete and rusted steel "
        "ramps, and the hill arena's grass, rock and painted pen walls. No maps; contains zero copyrighted game data.",
        "priority": 20,
        "rules": rules,
    }
    with open(os.path.join(HERE, "pack.json"), "w", encoding="utf-8") as f:
        json.dump(out, f, indent=2)
        f.write("\n")


def main():
    manifest()
    print(f"pack.json in {HERE}")


if __name__ == "__main__":
    main()
