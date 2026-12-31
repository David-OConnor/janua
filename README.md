# Janua: A web browser based on Ladybird

This uses [Ladybird's](https://ladybird.org/) browser engine, and this project would not have been possible without it. You can view *Janua* as a UI variant on Ladybird, with a different set of UI priorities. We are deeply indebted to Ladybird for their sound engineering, hard work, and important mission. Further, we are grateful to the [SerenityOS](https://serenityos.org/) team for building Ladybird's foundation.

Built on top of LibWebView, LibWeb, and LibJS, with a custom GUI. Our UI and menus take inspiration from Ladybird as a default, and deviate when convenient.


## Goals
- Fast and responsive
- Small memory footprint and executable size
- User-first; puts user priorities over that of website developers
- Easy-to-use UI with a well-chosen set of features
- Powerful bookmark management


## Installation

[Download from the releases page](https://github.com/David-OConnor/janua/releases).

- **Windows**: Run the `*_janua.exe` installer.
- **Linux**: Unzip, and run `setup_janua.sh` (Without `sudo`).
- **Mac**: Unzip and run `janua`.


### Linux distros we don't provide a binary for

Compile from source; see the *Compiling* section below.



## Functionality
- Bookmarks
- Password management / automatically save and fill out
- Extensions: Ones compatible with Chrome, Firefox, and Ladybird work here
- Search engine integration
- Tabs


## Not included
- Developer tools


## UI departures from Ladybird

### Bookmarks
Bookmark bar icons display reliably after an import, and without pre-loading each page. They periodically synchronize, handling cases where the upstream icon changes.

### Password management
Janua includes a Firefox-like / Chrome-like username and password management system.

### Plugins

### Settings and configuration

### Sync

### User overrides for style sheets

### Load extensions from a manifest.json



## Compiling

Install [Rust](https://rust-lang.org/tools/install/) and Ladybird.

```sh
cargo build --release
```
