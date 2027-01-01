# SubCast sync

A small server that keeps listening positions, played marks and Up next the same on every device that
runs SubCast, and adds up their listening statistics. It also shares stars, bookmarks, playlists, history,
folders and the settings of single podcasts. It is for one listener, and for one MinusPod server or for apps
that get their podcasts straight from the publishers. Those also share which podcasts are followed. Run a
second one if you use both.

    docker compose -f crates/subcast-sync/compose.yaml up -d --build
    docker exec subcast-sync subcast-sync token

Then open **Sync** in SubCast and enter `http://<this machine>:8090` and the token.

A second one, with its own data, on port 8091:

    docker run -d --name subcast-sync-2 --restart unless-stopped -p 8091:8090 -v subcast-sync-2:/data subcast-sync
    docker exec subcast-sync-2 subcast-sync token

- Everything is in the volume `subcast-sync`: the database `listening.db` and the file `token`. To
  change the token, delete that file and restart, or set `SUBCAST_SYNC_TOKEN` (16 characters or more).
- `SUBCAST_SYNC_PORT` changes the port, `SUBCAST_SYNC_DATA` the folder.
- It speaks plain HTTP. Keep it on your home network or VPN, or put it behind the HTTPS proxy you use for
  MinusPod.
- After an update of SubCast, update this service too: run the first command again. An older one still
  syncs, but without what was added since.
- Without a server, the addresses of the followed podcasts are in the database too. SubCast asks before it
  sends one that seems to hold a personal key. A service that already runs needs no update for this.
- It never talks to MinusPod or anything else. It learns episode titles from the app.

What it says to the app is in [`docs/listening-sync.md`](../../docs/listening-sync.md). If your MinusPod
answers the same request itself, you do not need this service: leave Sync empty in the app.
