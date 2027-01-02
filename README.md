# Janua: A web browser based on Ladybird

A web browser with an intuitive bookmark-management system, and intuitive UI. It supports your extensions. Designed for users, not web developers or search-engine providers. Tailored to practical workflows.

This uses [Ladybird's](https://ladybird.org/) browser engine, and this project would not have been possible without it. You can view *Janua* as a UI variant on Ladybird, with a different set of priorities. We are deeply indebted to Ladybird for their sound engineering and hard work. Further, we are grateful to the [SerenityOS](https://serenityos.org/) team for building Ladybird's foundation.

Built on top of [LibWebView](https://github.com/LadybirdBrowser/ladybird/tree/master/Libraries/LibWebView), [LibWeb](https://github.com/LadybirdBrowser/ladybird/tree/master/Libraries/LibWeb), and [LibJS](https://github.com/LadybirdBrowser/ladybird/tree/master/Libraries/LibJS), with a custom GUI. Our UI and menus take inspiration from Ladybird as a default, and deviate when convenient.


## Goals
- Fast and responsive
- Small memory footprint
- User-first; puts user priorities over that of website developers and corporate stakeholders
- Easy-to-use UI with a curated feature set
- Powerful bookmark management


## Installation

[Download from the releases page](https://github.com/David-OConnor/janua/releases).

- **Windows**: Run the `*_janua.exe` installer.
- **Linux**: Unzip, and run `setup_janua.sh` (Without `sudo`).
- **Mac** (Apple Silicon, macOS 14.4+): Unzip and move `Janua.app` to Applications. Ladybird is bundled. Janua is ad-hoc signed and may require approval in System Settings → Privacy & Security.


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
- File viewers for PDFs etc


## UI departures from Ladybird

### Password management
Firefox-like / Chrome-like username and password management

### Bookmarks
It's easy to choose the folder you're looking for when adding a bookmark. Intuitive bookmark management and organization tools.

Bookmark bar icons display reliably. They periodically synchronize, handling cases where the icon changes.

### Sync
Can sync bookmarks, settings, extensions, and tabs through an integrated web service.

### URL bar autocomplete
Press `Tab` to clear and focus the address bar. Type a few characters, then press `Tab` again to open the first suggestion. It will suggest items based on URL, page title, and bookmark name. This implies you may wish to bookmark pages you view occasionally, but wouldn't normally navigate to from menus, as the bar autocomplete can find them quickly.

Can select in settings between bookmarks only, or bookmarks and history. Control over how far back in history it looks. "Tab" navigates to the closest match.

### Extensions
Can search for extensions from *Firefox Addons*, and install/uninstall directly from the settings window.


### Settings and configuration
We've curated this to focus on what's important, deviating from Ladybird's when appropriate. Of interest, our interface unifies Bookmarks, Extensions, Passwords, and History under Settings, instead of treating these as separate entities. We think this makes the user interface less confusing, as it's all in one place.

The menu bar (top left) is simplified compared to Ladybird's.

### Dictionary lookup
Can look up the definitions of words and phrases under the right-click menu.

### Tabs
Pinned tabs can be unloaded (Automatically and manually). Includes a set of hotkeys for keyboard and mouse to make common operations easy. For example, Left mouse + Mouse 4 to close the tab (In addition to Ctrl + W), and Left mouse + Mouse 5 to bring up recently-closed tabs. A carefully-chosen set of items in the right-mouse-click menu.

### User overrides for style sheets
(todo)

## Hotkeys

On Mac, use Command for Ctrl and Option for Alt. Keep Control for Ctrl+Tab and Ctrl+Shift+Tab. Command+Y opens History, Command+[ and Command+] navigate back and forward, and Command+Shift+R forces a reload.

### Tabs and navigation

| Hotkey | Action |
| --- | --- |
| `Ctrl+T` | Open a new tab |
| `Ctrl+W` | Close the current tab unless pinned, or close an extension window |
| Hold the left mouse button, then press `Mouse4` (Back) | Close the current tab unless pinned |
| Hold the left mouse button, then press `Mouse5` (Forward) | Open the Recently closed tabs menu |
| `Ctrl+Shift+T` | Reopen the last closed tab |
| `Ctrl+Tab` | Switch to the next tab |
| `Ctrl+Shift+Tab` | Switch to the previous tab |
| `Ctrl+L` or `F6` | Select the address bar contents |
| `Tab` in the address bar | Open the first suggestion if available |
| `Enter` in the address bar | Open the address or search |
| `Esc` in the address bar | Restore the current page's address |
| `Alt+Left` | Go back |
| `Alt+Right` | Go forward |
| `Ctrl+R` or `F5` | Reload the page |
| `Ctrl+Click` on a link | Open it in a new tab |
| `Tab` | Clear and focus the address bar unless another control is using Tab |
| `Shift+Tab` | Focus the previous control |
| `Page Up` | Scroll up one screen |
| `Page Down` | Scroll down one screen |
| `Home` | Scroll to the top of the page |
| `End` | Scroll to the bottom of the page |
| `Ctrl+Q` | Quit Janua |

### Find and zoom

| Hotkey | Action |
| --- | --- |
| `Ctrl+F` | Find in page |
| `Ctrl+G`, `F3` or `Enter` (in the find field) | Next match |
| `Ctrl+Shift+G`, `Shift+F3` or `Shift+Enter` (in the find field) | Previous match |
| `Esc` | Close the find bar |
| `Ctrl++`, `Ctrl+=` or `Ctrl+Wheel Up` | Zoom in |
| `Ctrl+-` or `Ctrl+Wheel Down` | Zoom out |
| `Ctrl+0` | Reset zoom |

### Bookmarks

| Hotkey | Action |
| --- | --- |
| `Ctrl+D` | Add, edit, or remove the current page’s bookmark |
| `Ctrl+Shift+O` | Open the bookmark manager |
| `Ctrl+Shift+B` | Show or hide the bookmarks bar |
| `Ctrl+Click` on a bookmark | Open it in a new tab |
| `Enter` in the bookmark editor | Choose the highlighted folder, or save when the picker is closed |
| `Esc` | Close the folder picker, bookmark editor, or manager |

### Downloads, settings and prompts

| Hotkey | Action |
| --- | --- |
| `Ctrl+J` | Open Downloads |
| `Ctrl+,` | Open Settings |
| `Ctrl+Shift+Delete` | Open the Clear browsing data dialog |
| `Esc` in the new tab URL field | Discard edits |
| `Enter` in the search engine URL field | Add the search engine |
| `Enter` in the primary password form | Advance to confirmation, create the vault or unlock it |
| `Esc` | Dismiss a password prompt or extension popup |

### Text editing

| Hotkey | Action |
| --- | --- |
| `Ctrl+A` | Select all |
| `Ctrl+C` or `Ctrl+Insert` (Windows) | Copy |
| `Ctrl+X` or `Shift+Delete` (Windows) | Cut |
| `Ctrl+V` or `Shift+Insert` (Windows) | Paste |
| `Ctrl+Z` | Undo in a Janua text field |
| `Ctrl+Shift+Z` or `Ctrl+Y` | Redo in a Janua text field |




## Compiling

Install [Rust](https://rust-lang.org/tools/install/) and Ladybird.

On Mac, install Ladybird 2026.53.0 in Applications or set `JANUA_HUB` to its `Contents/MacOS/ladybird-hub`. Cargo also needs [software_manager](https://github.com/David-OConnor/software_manager) at `../software_manager`. Run `bash make_release_mac.sh` to build a standalone app with the matching Ladybird runtime.

```sh
cargo build --release
```
