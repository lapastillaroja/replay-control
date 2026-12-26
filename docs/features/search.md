# Search

Find games across your library or narrow the results to a few systems.

{{< screenshot "search-zelda.png" "Cross-system search results" >}}

## Global Search

Cross-system search accessible from the bottom nav Search tab, the home page search bar, or the `/` keyboard shortcut.

### How It Works

- Type at least two characters. Spaces don’t count. Results appear after a short pause.
- Leave the search box empty to browse by filters alone. Within a playlist, you can still search by a single character.
- Search matches against both ROM filenames and display names using word-level fuzzy matching
- Results are ranked with region preference bonuses and hack/translation penalties

### Filters

All filters are persisted in the URL, so you can share or bookmark filtered searches:

| Filter | Options |
|--------|---------|
| Genre | Any normalized genre (Action, Platform, Shooter, etc.) |
| Systems | Select one or more systems with games |
| Developer | Select a matching developer or manufacturer |
| Board | Select a matching arcade board |
| Min Rating | Minimum community rating threshold |
| Year Range | Filter by release year (min/max) |
| Multiplayer | Show only multiplayer games (2+ players) |
| Co-op | Show only cooperative games |
| Has achievements | Show only games with a RetroAchievements set |
| Hide Hacks | Exclude hack ROMs from results |
| Hide Translations | Exclude fan translations |
| Hide Betas | Exclude pre-release/beta ROMs |
| Hide Clones | Exclude clone/parent duplicates (arcade) |

### Recent Searches

Your last search queries are stored and displayed as quick-access chips on the search page.

### Random Game

Choose **Random Game** to open a game from the library. In Modern, **Random match** picks from all games matching your search, including games beyond the first page.
System game lists use the same action scoped to the current system.

## Combining filters

Select **Systems** to find and select one or more systems. You can also choose **Add filter** beside a system in the results.

{{< screenshot "search-capcom.png" "Developer search results" >}}

Try searching for **Capcom**. Choose **Add filter** beside the developer match to keep Capcom as a filter and clear the search box. Now type a game title, or search for **CPS-2** and add the [arcade board](arcade-boards.md) too.

Results include games from any selected system that match all the other filters. Remove an individual filter with **×** or choose **Clear all** to start again.

## Browsing in Modern

Choose **Release year** for a decade shortcut or enter your own range. Use the same year twice for a single year, or leave one end blank for an open range.

Under **Settings → Library & Games**, you can hide hacks, betas, clones and translations by default in new searches. This starts off and applies to this browser. Tap an active filter to include those games again. Smart Playlists keep the filters you chose.

Choose one system, developer or arcade board to see its game and favourite totals, play time when available and related filters. Select a **+** suggestion to narrow the search while keeping your current filters. These totals describe the whole collection. The result count below the filters reflects your current search.

On small screens, tap **About** to read a short Wikipedia excerpt where available. The excerpts work offline. Only opening the original article requires an internet connection.

Adding another system, developer or board hides the overview so you can focus on the matching games. Genre, year and other game filters keep it visible.

## My Playlists

In Modern, select **Save search** to create a **Smart Playlist**. Keep the suggested name or type your own. Matching games appear automatically as your library changes. Choose **Edit → Edit search** on the playlist to change its rules.

To pick games by hand, use **Add to playlist** beside a search result or on the game's page. Choose one or more lists, or create a new one. Adding or removing a game here leaves your RePlayOS favourites alone.

Open a playlist on Home or under **Settings → Library & Games → My Playlists**. Use the arrows in **My Playlists** to change the order. Open a playlist and choose **Edit** to rename, duplicate or delete it. Scroll sideways on Home to see all visible playlists in that order. Turn off **Show on Home** to hide its card. It stays in **My Playlists** and can still appear in the first five shortcuts on the empty Search page.

- Search, filter or sort within a playlist without changing its contents. **Random Game** picks from the current matches.
- On a manual playlist, choose **Edit** to drag games or enter a position. You can also send a game straight to the top or bottom.
- If a game disappears, its name stays in the playlist until you remove it. After moving files on a network share, rescan the library when the transfer finishes. Replay Control can reconnect a renamed game when it finds a unique match. Deleting a game through Replay Control removes it from manual playlists.

Playlists belong to the current library and are shared by browsers. Each library includes three manual and three Smart Playlists. RC Insiders can create unlimited lists and customize the artwork under **Edit**.

- **Covers** shows up to three covers in playlist order. Choose Stack, Featured or Panorama and optionally pin one game to the front.
- **System icons** shows the three most represented systems or one system you choose.
- **Upload image** uses your own JPEG, PNG or WebP image up to 8 MB.

If a pinned game or system leaves the playlist, automatic artwork takes over until it returns.

If access expires, existing playlists stay available. The limits only apply to creating new ones.
