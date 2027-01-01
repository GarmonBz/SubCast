# Listening sync

This is what SubCast speaks with the `subcast-sync` service. MinusPod from version 2.107.1 on has the same
address but its own names, which its `openapi.yaml` describes. `crates/minuspod-core/src/minuspod_sync.rs`
translates. SubCast uses that when it syncs with the MinusPod server itself. The differences that matter:

- Statistics are whole seconds.
- Episodes that MinusPod does not know are skipped. They stay on the device that has them.
- `changedAt` of 1 and 2 in `things` travels as a time in 1970 and 1973, as MinusPod corrects every time by
  the difference between the clocks.
- If a change loses, the answer has the winner only if this device has not seen it yet.

One request, `POST /api/v1/listening/sync`, with `Authorization: Bearer <token>`. A device sends what
changed on it and gets what changed elsewhere.

```json
{
  "now": 1798200000000,
  "since": 41,
  "episodes": [
    { "slug": "night-freight", "episodeId": "a1b2c3d4e5f6", "position": 812.5, "duration": 2811,
      "finished": false, "changedAt": 1798199990000, "title": "The 3 a.m. switchyard",
      "podcast": "Night Freight" }
  ],
  "upNext": {
    "changedAt": 1798199000000,
    "episodes": [{ "slug": "night-freight", "episodeId": "0f1e2d3c4b5a", "title": "Yard dogs" }]
  },
  "heard": {
    "cursor": 12,
    "days": [{ "device": "5be0...", "day": "2026-12-25", "slug": "night-freight",
               "listened": 1840, "faster": 368, "trimmed": 95, "skipped": 30, "ads": 212 }]
  }
}
```

```json
{ "library": "9c0e...", "cursor": 43, "more": false, "now": 1798200000120, "episodes": [], "upNext": null,
  "heard": { "cursor": 14, "days": [] } }
```

- Times are milliseconds since 1970. Positions and durations are seconds in the audio without ads.
- `since` is the `cursor` of the last answer, or 0. The answer has every episode changed after it, at
  most 500 at a time. If `more` is true, ask again with the new cursor.
- The newest change of an episode wins. The server corrects `changedAt` by the difference between `now`
  and its own clock, and treats times in the future as now.
- If a change that was sent loses, the answer has the winner, whatever `since` was.
- `upNext` is one list and the newest wins as a whole. Leave it out if it did not change here. In an
  answer, null means that there is nothing new.
- An episode that is marked as not played has position 0 and `finished` false.
- `library` names the collection. If it changes, for example after a restore from nothing, start again
  with `since` 0 and send everything.
- `title`, `podcast` and `duration` are optional. They let a device list an episode without asking.
- `heard` holds the statistics: the seconds that one device played of one podcast on one day, and the
  seconds saved by speed, trimmed silence, skipping and cut ads. Each device counts under a random name of its own and
  its counts only go up, so the server keeps the larger number, and a total is the sum over devices.
- `heard.cursor` works like `since`, on its own. `more` is also true while there are more days, which
  come at most 500 at a time too.
- `heard` is optional on both sides. A server that leaves it out keeps no statistics, and the devices
  hold theirs back until one does.
- `things` is whatever else devices share: `{"cursor": 7, "items": [{"kind": "star", "id": "...", "value": {},
  "changedAt": 1798199990000}]}`. `value` is any JSON up to 512 KB, or null for what was deleted. The server
  does not look into it. The newest change of each `kind` and `id` wins, and `things.cursor` works like
  `since`. A `changedAt` of up to 2 marks something from before the device shared anything: it counts only
  where there is nothing yet. `things` is optional like `heard`.
- The thing `playing` with the id `now` is the episode that was started last on any device: `slug`, `episodeId`,
  `title`, `podcast` and `duration`. The others put it in their player, paused, if nothing plays there.
- The thing `follow` is a podcast that is followed without a server. Its `id` is the slug, which is made from
  the address, and `value` is `{"url": "...", "title": "..."}`. Null means that it was left on a device.
- Errors have a JSON body with `error`: 400 for bad values, 401 for a bad token, 404 if the server does
  not have this feature, 429 with `Retry-After` when limited.
