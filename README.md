# Janua: A web browser based on Ladybird

This uses [Ladybird's](https://ladybird.org/) browser engine, and this project would not have been possible without it. You can view *Janua* as a UI variant on Ladybird, with a different set of UI priorities. We are deeply indebted to Ladybird for their sound engineering, hard work, and important mission. Further, we are grateful to the [SerenityOS](https://serenityos.org/) team for building Ladybird's foundation.

## Goals
- Fast and responsive
- User-first; puts user priorities over that of website developers
- Easy-to-use UI


## UI departures from Ladybird

### Bookmarks

### Password management

### Plugins

### Settings and configuration

### Sync

### User overrides for style sheets

## Build and run

Install Rust and Ladybird 2026.53.0. If Janua can't find Ladybird, set `JANUA_HUB` to the full path of `ladybird-hub` (`ladybird-hub.exe` on Windows).

```sh
cargo run --release
```
