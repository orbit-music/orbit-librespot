# Orbit's fork of librespot

A fork of [librespot](https://github.com/librespot-org/librespot) for
[Orbit Music](https://github.com/orbit-music/orbit), under the same MIT license (see `LICENSE`).
Our changes are on the `orbit` branch, which starts from
[`15e02e8`](https://github.com/librespot-org/librespot/commit/15e02e86c72d96dd39d548e3749f00abe39ffdde)
(7 November 2026). The `dev` branch is librespot's own.

## What we changed

librespot is written as a command-line program. These changes make it behave inside an app.

- **Browser sign-in** (`oauth/src/authorization.rs`, new): `OAuthClient::begin` hands over the
  page's address, can be cancelled, checks that the answer belongs to this sign-in, ignores stray
  browser requests, and reports a refusal instead of failing to find a code.
- **Audio output** (`playback/src/audio_backend/rodio.rs`): opened when playback starts and closed
  when it stops, instead of once at startup. A missing device pauses playback instead of
  panicking.
- **Free accounts** (`core/src/session.rs`, `connect/src/spirc.rs`, `playback/src/player.rs`):
  keep their session, for tokens and metadata, instead of exiting the program. `Spirc` and
  `Player` refuse them, so playing music stays Premium only. `Session::is_premium` tells which it
  is, and `Spirc::new` accepts a session that is already connected.
- **Tokens** (`core/src/token.rs`): `get_token` uses login5. The keymaster endpoint it used has
  answered 403 since August 2025
  ([#1532](https://github.com/librespot-org/librespot/issues/1532)).
- **Profile** (`core/src/spclient.rs`): `set_profile_image`, `remove_profile_image` and
  `set_profile_name`, with the same requests as Spotify's web player. They are not part of its
  public API. `protocol/build.rs` also compiles `identity.proto` for them.
- **Library** (`core/src/spclient.rs`, `core/src/http_client.rs`): `get_collection_page` lists saved
  songs, albums and artists from the service the web player uses, and `get_metadata_batch`
  describes many at once. `HttpClient::get` downloads a plain address.
- **Search** (`core/src/spclient.rs`): `run_query` asks the service Spotify's own apps search with.
  It knows each query by a hash, which Spotify changes from time to time. The app keeps the ones it
  uses in `src/spotify/search.rs`.
- **Sound** (`playback/src/player.rs`): `set_bitrate` and `set_normalisation` change them while the
  player runs.
- **State updates** (`connect/src/spirc.rs`): commands given to `Spirc` report the new state once
  they pause for 200 ms, instead of sending a request each. Loading still reports at once.
- **Login packet** (`core/src/connection/mod.rs`): says outright that the client is not `limited`,
  and reports Linux instead of an unknown system, as the handshake does.
- **Refused logins** (`core/src/connection/mod.rs`, `core/src/lib.rs`): `LoginError` is public and
  says whether signing in again or a Premium subscription is what would help.
- **Connect loop** (`connect/src/spirc.rs`): ends once every `Spirc` handle is dropped, instead of
  spinning. Commands that fail are logged as warnings.
- **Version details** (`core/src/version.rs`): plain constants, so `core` needs no build script
  and no git history.

## Taking changes from upstream

Sync the `dev` branch on GitHub, merge it into `orbit`, and update the commit above and in
`core/src/version.rs`. Then run `cargo update -p librespot-core` in Orbit to use the result.
