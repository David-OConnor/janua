# Janua: A web browser based on Ladybird

This uses [Ladybird's](https://ladybird.org/) browser engine, and this project would not have been possible without it. You can view *Janua* as a UI variant on Ladybird, with a different set of UI priorities. We are deeply indebted to Ladybird for their sound engineering, hard work, and important mission. Further, we are grateful to the [SerenityOS](https://serenityos.org/) team for building Ladybird's foundation.

Built on top of LibWebView, LibWeb, and LibJS, with a custom GUI. Our UI and menus take inspiration from Ladybird as a default, and deviate when convenient.


## Goals
- Fast and responsive
- User-first; puts user priorities over that of website developers
- Easy-to-use UI


## Installation

[Download from the releases page](https://github.com/David-OConnor/janua/releases).

- **Windows**: Run the `*_janua.exe` installer.
- **Linux**: Unzip, and run `setup_janua.sh` (Without `sudo`).
- **Mac**: Unzip and run `janua`.


### Linux distros we don't provide a binary for

Compile from source by [downloading and installing Rust](https://www.rust-lang.org/tools/install), then running `cargo build --release` from a CLI in the project directory.


## UI departures from Ladybird

### Bookmarks
Bookmark bar icons display reliably, and without pre-loading each page.

### Password management
Janua includes a Firefox-like username/password management system.

### Plugins

### Settings and configuration

### Sync

### User overrides for style sheets


## Compiling

Install [Rust](https://rust-lang.org/tools/install/) and Ladybird.

```sh
cargo build --release
```
