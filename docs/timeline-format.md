# Recorded flight format

A recorded flight is a JSON file that Pilot Development replays as ships. Import one from
the Import recording button in the top bar. Several files can be picked at once, one per
pilot, and they are joined into one replay.

```json
{
  "format": "bvpd-timeline",
  "version": 1,
  "clock": "utc",
  "zone": "Stanton",
  "origin": [0, 0, 0],
  "ships": [
    {
      "name": "Blue 1",
      "hull": "gladius",
      "team": "blue",
      "gun": "panther",
      "color": "#4da3ff",
      "samples": [
        { "t": 0.0, "p": [0, 0, 0], "heading": 0, "pitch": 0, "roll": 0 },
        { "t": 1.0, "p": [0, 10, 220], "heading": 5, "boost": true, "fire": true }
      ]
    }
  ]
}
```

| Field | Meaning |
|---|---|
| `clock` | Optional. `utc` means every `t` is Unix time in seconds. Files picked together then line up by the clock, and are refused if they were not made at the same time. Without it, files picked together all start at once. |
| `zone` | Optional. The name of the space the positions are measured in. Files picked together must share it. |
| `origin` | Optional. Subtracted from every position. Without it the scene is centred on where the ships start. |
| `hull` | Optional. One of `gladius`, `buccaneer`, `arrow`, `hornet`, `wolf` (the L-21), `wolf22` (the L-22 Alpha Wolf), `m80`, `meteor`, `mantis`, `perseus`, `polaris`, `idris`. |
| `team` | Optional. `blue` or `red`. Sets the colour when `color` is absent, and decides who shoots at whom (below). The team can also be set on each ship after import. |
| `gun` | Optional. The guns the ship carries: `panther` (CF repeaters), `ndb` (NDBs) or `m5a` (M cannons), and on the two Wolves only `relentless` (Relentless gatlings) or `axiom` (Axiom repeaters). The Wolves' guns are built in, so a Wolf takes neither of the first three and no other hull takes a Wolf's. Without it, or with guns the hull cannot carry, the ship fires its own: Relentless gatlings on the L-21, Axiom repeaters on the L-22, CF repeaters on the rest. It can also be changed on each ship after import. |
| `color` | Optional. Six digit hex colour. |
| `lost` | Optional. The time, on the same clock as `t`, when the ship was destroyed. The replay ends the ship there with an explosion. |
| `t` | Seconds. Any spacing; samples are sorted, smoothed and resampled to 20 a second. |
| `p` | Position in metres as `[x, y, z]`, with y up. Heading 0 looks along +z, heading 90 along +x. |
| `q` | Optional orientation as a quaternion `[x, y, z, w]` in the same axes (nose +z, canopy +y). |
| `heading`, `pitch`, `roll` | Optional orientation in degrees, used when `q` is absent. Pitch is nose up, roll is right wing down. |
| `boost`, `fire`, `chaff` | Optional. True while the ship is doing it. |

When no sample in a ship carries `fire`, the replay works it out. For each ship of the other team within 800 m
it finds the lead pip: the point a bolt from the ship's guns must be sent to so that it meets that ship, taking
the bolt's speed and both ships' velocities as they are at that moment. The ship fires while its nose is within
3 degrees of that pip, and its bolts fly at the pip. Ships with no team neither fire nor draw fire.

When no sample carries `boost`, the replay works that out too: the ship is boosting while it holds a speed
above its SCM speed, or pushes harder than its thrusters give without boost.

With no orientation at all, the nose follows the direction of travel. A ship needs at least two
samples. A recording is cut off after 1,000 seconds.

This recorder writes this format, one ship per file, with `clock` and `zone` set.
