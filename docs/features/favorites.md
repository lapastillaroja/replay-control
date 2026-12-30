# Favorites

Keep your RePlayOS favorites visible in Replay Control.

{{< screenshot "favorites-mobile.png" "Favorites page" >}}

Favorites are not a separate Replay Control-only list. They come from the actual favorites stored by RePlayOS, and changes made in Replay Control sync back to that same source.

Replay Control turns that device shortlist into a richer collection view: artwork, metadata, recently added favorites, and custom organization that makes a large favorites list easier to explore.

{{< screenshot "favorites.png" "Favorites page desktop layout with featured favorite, recently added row, and system groups" >}}

## Favorite Views

The main Favorites view highlights the list from a few useful angles:

- A featured card for the most recently favorited game
- A recently added row sorted newest first
- Per-system groups showing where your favorite games live
- A flat list mode when you prefer one continuous list

{{< screenshot "favorites-grouped-mobile.png" "Favorites organized by system" >}}

## Import and export favorites

In Modern, open **Favourites → Import and export favourites** at the bottom of the page.

- **Export ZIP** saves your RePlayOS favorites and their folders. Games are excluded.
- Choose a backup ZIP to restore those folders, or select one or more `.fav` files to add individual favorites. For individual files, Replay Control matches the system and game filename even if the game is in a different folder.

Select **Preview import** to check how many favorites will be added and which games are missing. Select **Import favourites** to confirm. Existing files are preserved. If a game is missing, add it to the library and scan again before retrying.

## Organization Preview

{{< screenshot "favorites-organize-ui-mobile.png" "Organize favorites by developer" >}}

The organization tool is the page's power feature. It can reshape favorites into browsable folders without changing which games are favorited on RePlayOS.

Favorites can be grouped by one or two criteria:

- Developer
- Genre
- System
- Player count
- Rating
- Alphabetical range

Before applying a new organization, the preview shows the folders that will be created. Organized views stay in place until you change or clear them.

{{< screenshot "favorites-organize-ui.png" "Preview before applying a favorites organization" >}}

## Adding and Removing Favorites

Use the star on a game card or game detail page to add or remove a favorite. The change is written to RePlayOS favorites, so the device and the web app stay aligned.

Removing a favorite asks for confirmation, so a stray tap does not silently remove a game from your shortlist.

If you remove a favorite from inside an organized folder, the game disappears from that view immediately.

## Favorite-Based Recommendations

Favorites also feed personalized discovery:

- **Because You Love [Game]** finds games with related genre/developer signals
- **More from [Series]** surfaces other games in the same series that are not already favorited

See [Recommendations](recommendations.md) for the full home-page and favorites recommendation model.
