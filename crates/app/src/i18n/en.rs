use super::Key;

pub fn translate(key: Key) -> &'static str {
    match key {
        Key::RcPost => {
            "Use the latest code from the members-only Patreon post. Replace it here when it expires. Your playlists stay available."
        }
        Key::RcSupport => "Support Replay Control on Patreon",
        Key::RcLearnMore => "Learn more about Replay Control",
        Key::FavBackup => "Back up favourites",
        Key::FavExport => "Export ZIP",
        Key::FavPreview => "Preview import",
        Key::FavImport => "Import favourites",
        Key::FavSummary => "New {0} · Duplicates {1} · Missing games {2} · Conflicts {3}",
        Key::FavHint => {
            "Only favourite markers and folders are included. Existing files are never replaced."
        }
        Key::FavExportFailed => {
            "Could not export all favourites. Check the favourite files and storage, then try again."
        }
        Key::FavFail => "Check the ZIP file and storage, then try again.",
        Key::PlManual => "Playlist",
        Key::PlSmart => "Smart Playlist",
        Key::PlCreate => "Create playlist",
        Key::PlAdd => "Add to playlist",
        Key::PlName => "Playlist name",
        Key::PlManage => "Manage",
        Key::PlUnlimited => "Unlimited with RC Insiders",
        Key::PlLimit => {
            "You can create up to {0} playlists of each type. You can still edit your existing playlists."
        }
        Key::RcSettings => "RC Insiders settings",
        Key::PlCustomArt => "Custom artwork · RC Insiders",
        Key::PlMissing => "Playlist unavailable in this library.",
        Key::PlUnavailable => "Unavailable",
        Key::PlScan => "Changed files on the network? Rescan your library after transfers finish.",
        Key::PlVisible => "Show on Home",
        Key::PlCount => "{0} games",
        Key::PlNewest => "Newest first",
        Key::PlDuplicate => "Duplicate",
        Key::PlTop => "Move to top",
        Key::PlBottom => "Move to bottom",
        Key::PlPosition => "Move to position",
        Key::PlRemove => "Remove from playlist",
        Key::PlDefault => "Playlist order",
        Key::PlAdded => "Recently added",
        Key::PlMore => "Show more",
        Key::PlFilter => "Search within this playlist",
        Key::PlEmpty => "No matching games",
        Key::PlVisibilityHint => "Scroll through all visible playlists in My Playlists order.",
        Key::PlUp => "Move up",
        Key::PlDown => "Move down",
        Key::PlStack => "Stack",
        Key::PlFeatured => "Featured",
        Key::PlPanorama => "Panorama",
        Key::PlIcons => "System icons",
        Key::PlCovers => "Covers",
        Key::PlFront => "Front cover",
        Key::PlCoverHint => "Pin a game or use the first three available covers.",
        Key::PlIconHint => "Choose one system or show up to three by game count.",
        Key::PlFallback => "Your pick will return when it matches again.",
        Key::PlFind => "Find a cover in this playlist",
        Key::PlNoCovers => "No covers available",
        Key::PlPending => "Unsaved preview",
        Key::PlSaved => "Current artwork",
        Key::PlSource => "Artwork source",
        Key::PlLayout => "Cover layout",
        Key::PlArt => "Artwork",
        Key::PlAuto => "Automatic",
        Key::PlUpload => "Upload image",
        Key::PlDone => "Done",
        Key::PlSort => "Sort",
        Key::PlError => "Couldn’t load playlists.",
        Key::PlBack => "Back to playlist",
        Key::PlEdit => "Edit",
        Key::PlFiles => "JPEG, PNG or WebP · Up to 8 MB",
        // App chrome
        Key::RcInsiders => "RC Insiders",
        Key::InterfaceTitle => "Interface",
        Key::ClassicUi => "Classic",
        Key::ModernUi => "Modern",
        Key::UseClassic => "Use Classic",
        Key::RcDevelopment => "RC Insiders enabled for development",
        Key::RcActive => "RC Insiders is active on this installation.",
        Key::RcInactive => "RC Insiders is inactive.",
        Key::RcInvalid => "Couldn’t save this code. Check the code and device clock.",
        Key::RcFuture => "This code isn’t active yet. Check the device clock.",
        Key::RcExpired => "Your RC Insiders code has expired.",
        Key::RcExplanation => {
            "Everyone can create three playlists and three Smart Playlists. RC Insiders get unlimited lists, custom covers and favourites backups. RePlayOS codes are separate."
        }
        Key::RcLocal => "Manage your code locally on the host.",
        Key::RcOwner => {
            "Code management requires administrator access, HTTPS and a compatible build."
        }
        Key::RcCode => "RC Insiders code",
        Key::RcRemove => "Remove code",
        Key::NavGames => "Games",
        Key::NavFavorites => "Favourites",
        Key::NavSearch => "Search",
        Key::NavSettings => "Settings",

        // Home page
        Key::HomeNowPlaying => "Now Playing",
        Key::HomeSortName => "Name",
        Key::HomeSortTime => "Most played",
        Key::HomeSortFavorites => "Most favourited",
        Key::ShelfPrevious => "Previous games",
        Key::ShelfNext => "Next games",
        Key::HomeResumeError => {
            "Could not resume. Check the game and load the slot from the game page."
        }
        Key::HomeLastPlayed => "Last Played",
        Key::HomeRecentlyPlayed => "Recently Played",
        Key::HomeLibrary => "Library",
        Key::HomeNoGamesPlayed => "No games played yet",
        Key::HomeNoRecent => "No recent games",
        Key::HomeDeleteRecent => "Remove from recents",
        Key::HomeDeleteRecentConfirm => "Remove this game from recents?",
        Key::HomeDiscover => "Discover",

        // Stats
        Key::StatsGames => "Games",
        Key::StatsFavorites => "Favorites",
        Key::CountGames => "{0} games",
        Key::CountGamesPartial => "{0} / {1} games",
        Key::CollectionFilters => "Filters",
        Key::CollectionAbout => "About",
        Key::FavoritesSummary => "Favourites {0} · Systems {1}",
        Key::CountFavorites => "{0} favorites",
        Key::CountFavoritesPartial => "{0} / {1} favorites",

        // Games page
        Key::GamesSearchPlaceholder => "Search games...",
        Key::GamesBack => "\u{2190} Back",
        Key::GamesNoGames => "No games",
        Key::GamesLoadingRoms => "Loading ROMs...",
        Key::GamesLoadError => "Couldn't load games",
        Key::GamesLoadMore => "Load more",

        // Favorites page
        Key::FavoritesTitle => "Favorites",
        Key::FavoritesViewGrouped => "View: Grouped",
        Key::FavoritesList => "List",
        Key::FavoritesFolders => "Folders",
        Key::FavoritesUnfiled => "Unfiled",
        Key::FavoritesFilter => "Filter favourites…",
        Key::FavoritesViewFlat => "View: Flat",
        Key::FavoritesEmpty => "No favorites yet",
        Key::FavoritesLatestAdded => "Latest Added",
        Key::FavoritesRecentlyAdded => "Recently Added",
        Key::FavoritesBySystem => "By System",
        Key::FavoritesAll => "All Favourites",
        Key::FavoritesRemoveConfirm => "Remove {0} from favorites?",

        // Organize favorites
        Key::OrganizeTitle => "Organize Favourites",
        Key::OrganizeDescription => "Group games into folders on your device",
        Key::OrganizePrimary => "Organize by",
        Key::OrganizeSecondary => "Then by (optional)",
        Key::OrganizeNone => "None",
        Key::OrganizeSystem => "By System",
        Key::OrganizeGenre => "By Genre",
        Key::OrganizePlayers => "By Players",
        Key::OrganizeRating => "By Rating",
        Key::OrganizeAlphabetical => "Alphabetical",
        Key::OrganizeDeveloper => "By Developer",
        Key::OrganizeBoard => "By Board",
        Key::OrganizeKeepOriginals => "Keep copy in root",
        Key::OrganizeKeepHint => {
            "Keeps original files at root so RePlayOS UI still shows all favorites"
        }
        Key::OrganizeApply => "Organize",
        Key::OrganizeOrganizing => "Organizing...",
        Key::OrganizeFlatten => "Flatten All",
        Key::OrganizeFlattening => "Flattening...",
        Key::OrganizeDone => "organized",
        Key::OrganizeFlattened => "favorites moved to root",
        Key::OrganizeAlreadyFlat => "All favorites are already at root",
        Key::OrganizePreview => "Preview",
        Key::OrganizePreviewUnknown => "Unknown",

        // Hostname settings
        Key::MoreHostname => "Hostname",
        Key::HostnameTitle => "Hostname",
        Key::HostnameLabel => "Hostname",
        Key::HostnameHint => {
            "Sets the network name for this RePlayOS system. Use lowercase letters, digits, and hyphens (e.g., replay-living-room)."
        }
        Key::HostnameSaved => {
            "Hostname updated. Reboot may be needed for mDNS (.local) to fully update."
        }
        Key::HostnameInvalid => "Invalid hostname",

        // Password change
        Key::MorePassword => "Change Password",
        Key::PasswordTitle => "Change Password",
        Key::PasswordCurrent => "Current Password",
        Key::PasswordNew => "New Password",
        Key::PasswordConfirm => "Confirm New Password",
        Key::PasswordSave => "Change Password",
        Key::PasswordSuccess => "Password changed successfully",
        Key::PasswordMismatch => "Passwords do not match",
        Key::PasswordWrongCurrent => "Current password is incorrect",
        Key::PasswordEmpty => "Password cannot be empty",
        Key::PasswordDevSkip => "Password change not available in development mode",
        Key::PasswordDeployHint => {
            "After changing the password, use PI_PASS=yourpassword when running dev.sh or install.sh."
        }

        // GitHub API key
        Key::MoreGithub => "GitHub API Key",
        Key::GithubTitle => "GitHub API Key",
        Key::GithubLabel => "Personal Access Token",
        Key::GithubHint => {
            "Optional. Increases the GitHub API rate limit from 60 to 5,000 requests/hour for thumbnail indexing. Create a token at github.com/settings/tokens (no scopes needed)."
        }

        // Settings page
        Key::SettingsTitle => "Settings",
        Key::SettingsPrivacy => "Access & privacy",
        Key::WifiSetup => "Set up Wi-Fi",
        Key::WifiConfigured => "Configured network",
        Key::ShowValue => "Show value",
        Key::HideValue => "Hide value",
        Key::SettingsFind => "Find a setting",
        Key::SettingsChannel => "Update channel",
        Key::SettingsSectionAppearance => "Appearance",
        Key::SettingsSectionLibraryGames => "Library & Games",
        Key::StandaloneStorageLocation => "Storage location",
        Key::StandaloneStorageLocalHint => {
            "To change storage, open Replay Control on this computer using localhost."
        }
        Key::StorageSetupTitle => "Choose your storage location",
        Key::StorageSetupBack => "← Settings",
        Key::StorageSetupStep => "SETUP · STEP 1 OF 2",
        Key::StorageSetupIntro => {
            "Select the folder that contains roms/. Replay Control will also use sibling folders such as bios/, saves/, and captures/ when present."
        }
        Key::StorageSetupNext => {
            "Next, Replay Control will download game metadata. Its download and database use /var/lib/replay-control/ on this computer; downloaded library artwork stays with the selected storage folder."
        }
        Key::StorageSetupPathLabel => "Storage root on this computer",
        Key::StorageSetupBrowse => "Browse",
        Key::StorageSetupParent => "Parent folder",
        Key::StorageSetupSelect => "Use this folder",
        Key::StorageSetupCurrent => "Current storage: {0}",
        Key::StorageSetupNone => "No storage location selected yet.",
        Key::StorageSetupUnavailable => "The configured storage is unavailable: {0}",
        Key::StorageSetupFound => {
            "Storage root found. Replay Control will read games from {0}/roms/."
        }
        Key::StorageSetupInvalid => "This folder does not contain a readable roms/ directory.",
        Key::StorageSetupBrowseFailed => "Could not browse folders.",
        Key::StorageSetupSwitching => "Switching storage and checking the new library…",
        Key::StorageSetupSwitchTimeout => {
            "The switch is taking longer than expected. Check replay-control.service on this computer, then refresh this page."
        }
        Key::StorageSetupSwitchFailed => "The storage switch did not finish.",
        Key::StorageSetupCouldNotSwitch => "Could not switch storage.",
        Key::StorageSetupSelectDirectory => "Select a directory.",
        Key::StorageSetupAlreadySelected => "This folder is already selected.",
        Key::StorageSetupInvalidPath => "The path contains an invalid character.",
        Key::StorageSetupSwitchBusy => {
            "A storage switch is already in progress. Try again after it finishes."
        }
        Key::StorageSetupValidationRequired => {
            "This folder must contain a readable roms/ directory."
        }
        Key::StorageSetupSwitchRestored => {
            "The selected folder could not start Replay Control. The previous storage selection was restored."
        }
        Key::StorageSetupSwitchInterrupted => {
            "The storage switch stopped before reporting a result. Restart Replay Control to restore the previous selection."
        }
        Key::StorageSetupSwitchStartFailed => "Could not start the storage switch.",
        Key::StorageSetupPackageOnly => "Storage switching is available in packaged installs.",
        Key::SettingsSectionDeviceNetwork => "Device Network",
        Key::SettingsSectionAccess => "Access & Security",
        Key::SettingsSectionSystem => "System",
        Key::AccessSecurityTitle => "Access & Security",
        Key::AccessHttpsTitle => "HTTPS",
        Key::AccessHttpsEnabled => "Secure local access on port 8443",
        Key::AccessCertificateTitle => "Certificate",
        Key::AccessCertificateLocal => "Self-signed certificate managed automatically",
        Key::AccessCertificateMode => "Mode",
        Key::AccessCertificateGenerated => "Generated",
        Key::AccessCertificateExpires => "Expires",
        Key::AccessCertificateFingerprint => "SHA-256 fingerprint",
        Key::AccessCertificateCoveredNames => "Covered names",
        Key::AccessCertificateCurrentNames => "Current device names",
        Key::AccessCertificateMissingCoverage => "Missing coverage",
        Key::AccessCertificateCovered => "All current access names are covered",
        Key::AccessCertificateRegenerate => "Regenerate certificate",
        Key::AccessCertificateRegenerateConfirm => {
            "Regenerate the HTTPS certificate? Replay Control will restart and this page will briefly disconnect — reconnect in a moment and accept the local security exception again."
        }
        Key::AccessCertificateRegenerated => {
            "Certificate regenerated. Replay Control is restarting — reconnect in a moment and accept the new certificate."
        }
        Key::AccessCertificateTrustHint => {
            "Regenerating the certificate may require accepting the local security exception again."
        }
        Key::AccessDowngradeUnavailableHint => {
            "Available only when you sign in with the access code and then elevate to admin."
        }
        Key::AccessNormalUserTitle => "Normal user access",
        Key::AccessNormalUserReplayOs => {
            "Uses the RePlayOS Net Control pairing code for launch and player controls."
        }
        Key::AccessManageReplayOs => "Manage RePlayOS connection",
        Key::AccessDevicePasswordTitle => "Device password",
        Key::AccessDevicePasswordSummary => "Root password for device-level changes",
        Key::AccessDevicePasswordHint => {
            "Changes the RePlayOS root password used for admin-level device access."
        }
        Key::AccessAdminTimeoutTitle => "Admin unlock duration",
        Key::AccessAdminTimeoutHint => {
            "How long admin access stays unlocked after entering the device password."
        }
        Key::AccessAdminTimeoutOneHour => "1 hour",
        Key::AccessAdminTimeoutThreeHours => "3 hours",
        Key::AccessAdminTimeoutTwelveHours => "12 hours",
        Key::LoginTitle => "Sign in",
        Key::LoginWelcomeTitle => "Welcome to Replay Control",
        Key::LoginWelcomeBody => {
            "Sign in here. Use the Net Control code for normal access, or the device password for admin settings."
        }
        Key::LoginUserTitle => "Normal user access",
        Key::LoginUserCodeLabel => "Net Control code",
        Key::LoginUserCodeHint => {
            "On the TV, enable NET CONTROL in SYSTEM > OPTIONS, then read the NET CONTROL CODE from SYSTEM > INFORMATION."
        }
        Key::LoginUserSubmit => "Sign in with code",
        Key::LoginAdminTitle => "Admin access",
        Key::LoginAdminPasswordLabel => "Device password",
        Key::LoginAdminHint => {
            "Uses the RePlayOS root password. Admin access is for Wi-Fi, NFS, hostname, updates, and device-level changes."
        }
        Key::LoginAdminSubmit => "Sign in as admin",
        Key::LoginSuccessUser => "Signed in with normal user access",
        Key::LoginSuccessAdmin => "Signed in with admin access",
        Key::LoginDowngrade => "Switch to normal user",
        Key::LoginDowngradeSuccess => "Switched to normal user access",
        Key::LoginLogout => "Sign out",
        Key::LoginLogoutAll => "Sign out all sessions",
        Key::LoginLogoutAllConfirm => "Sign out every Replay Control session?",
        Key::LoginContinue => "Continue",
        Key::LoginLanguage => "Language",
        Key::LoginCurrentRole => "Current access",
        Key::LoginAdminTimeRemaining => "Admin time remaining",
        Key::LoginSessionTimeRemaining => "Session time remaining",
        Key::LoginStandaloneOpenTitle => "Open standalone mode",
        Key::LoginStandaloneOpenHint => {
            "This off-device library is open locally. Sign-in is only used on a RePlayOS device."
        }
        Key::FirstSetupTitle => "First setup",
        Key::FirstSetupBody => {
            "Set up access here. Confirm the device password once to continue as admin."
        }
        Key::FirstSetupPasswordTitle => "Confirm device access",
        Key::FirstSetupPasswordHint => {
            "Enter the current RePlayOS root password. On a fresh image, the default password is replayos."
        }
        Key::FirstSetupSubmit => "Continue as admin",
        Key::AuthRoleAnonymous => "Not signed in",
        Key::AuthRoleOpen => "Open access",
        Key::AuthRoleUser => "Normal user",
        Key::AuthRoleAdmin => "Admin",

        // More page (legacy keys)
        Key::MoreSectionGamePreferences => "Game Preferences",
        Key::MoreWifi => "Wi-Fi Configuration",
        Key::MoreNfs => "NFS Share Settings",
        Key::MoreStorage => "Storage",
        Key::MorePath => "Path",
        Key::MoreDiskTotal => "Disk Total",
        Key::MoreDiskUsed => "Disk Used",
        Key::MoreDiskAvailable => "Disk Available",
        Key::MoreEthernetIp => "Ethernet IP",
        Key::MoreWifiIp => "Wi-Fi IP",
        Key::MoreEthernetMac => "Ethernet MAC",
        Key::MoreWifiMac => "Wi-Fi MAC",
        Key::MoreNotConnected => "Not connected",
        Key::MoreModel => "Model",
        Key::MoreCpuTemperature => "CPU temperature",
        Key::MoreAvailableRam => "Available RAM",
        Key::MoreUptime => "Uptime",

        // App language (UI locale selector)
        Key::LocaleTitle => "App Language",
        Key::LocaleSaved => "Language saved",
        Key::LocaleAuto => "Automatic",
        Key::LocaleEn => "English",
        Key::LocaleEs => "Spanish - Español",
        Key::LocaleJa => "Japanese - 日本語",

        // Text size
        Key::MoreTextSize => "Text Size",
        Key::MoreTextSizeHint => "Adjust the app text size",

        // Region preference
        Key::RegionTitle => "Region Preferences",
        Key::RegionHint => {
            "Games from your primary region appear first. The secondary region is used as a fallback when your primary isn't available."
        }
        Key::RegionPrimaryLabel => "Primary",
        Key::RegionSecondaryLabel => "Secondary",
        Key::RegionUsa => "USA",
        Key::RegionEurope => "Europe",
        Key::RegionJapan => "Japan",
        Key::RegionWorld => "World",
        Key::RegionSaved => "Region preference saved",
        Key::RegionNone => "None (use default order)",

        // Language preference (for game documents)
        Key::LanguageTitle => "Language",
        Key::LanguageHint => {
            "Preferred language for game manuals and documents. Auto derives from your region preference."
        }
        Key::LanguagePrimaryLabel => "Primary",
        Key::LanguageSecondaryLabel => "Secondary",
        Key::LanguageAuto => "Auto (from region)",
        Key::LanguageEn => "English",
        Key::LanguageEs => "Spanish",
        Key::LanguageFr => "French",
        Key::LanguageDe => "German",
        Key::LanguageIt => "Italian",
        Key::LanguageJa => "Japanese",
        Key::LanguagePt => "Portuguese",
        Key::LanguageSaved => "Language preference saved",

        // RetroAchievements settings
        Key::MoreRetroAchievements => "RetroAchievements",
        Key::RetroAchievementsTitle => "RetroAchievements",
        Key::RetroAchievementsUsername => "Username",
        Key::RetroAchievementsPassword => "Password",
        Key::RetroAchievementsPasswordSaved => "Password saved",
        Key::RetroAchievementsPasswordMissing => "No password saved",
        Key::RetroAchievementsCredentialsRequired => {
            "Enter both username and password, or use Clear & Reboot RePlayOS to remove the saved account."
        }
        Key::RetroAchievementsSaveRestart => "Save & Reboot RePlayOS",
        Key::RetroAchievementsClearRestart => "Clear & Reboot RePlayOS",
        Key::RetroAchievementsSaved => "RetroAchievements credentials updated",
        Key::ReplayInsiderTitle => "RePlayOS Insider",
        Key::ReplayInsiderActive => "Insider access is active",
        Key::ReplayInsiderInactive => "Insider access is not active",
        Key::ReplayInsiderUnknown => "Insider activation status is unavailable",
        Key::ReplayInsiderRequired => {
            "Launching this system requires active RePlayOS Insider access. You can still browse its games and metadata."
        }
        Key::ReplayCapabilitiesChecking => "Checking RePlayOS capabilities…",
        Key::ReplayFeatureRequiresVersion => "This feature requires RePlayOS {0} or newer.",
        Key::ReplayFeatureUnknownVersion => {
            "Feature support could not be verified because the RePlayOS version is unknown."
        }
        Key::ReplayCapabilitiesUnavailable => {
            "Could not check RePlayOS capabilities. Check the connection and try again."
        }
        Key::ReplayNativeGamesUnavailable => "Native Games requires a Raspberry Pi 4 or 5.",
        Key::ReplayVulkanUnavailable => {
            "This system needs Vulkan, which RePlayOS currently supports only on Raspberry Pi 5."
        }
        Key::ReplayVulkanRequired => {
            "This system needs Vulkan. On the TV, open RePlay Options → Video → Preferred Renderer and select Vulkan, then try again."
        }
        Key::ReplayInsiderHint => {
            "Enter the insider token supplied by RePlayOS to access eligible beta builds. The token is write-only and is never returned to the browser."
        }
        Key::ReplayInsiderToken => "Insider token",
        Key::ReplayInsiderTokenSaved => "Insider token saved",
        Key::ReplayInsiderTokenMissing => "No insider token saved",
        Key::ReplayInsiderSaveRestart => "Save & Reboot RePlayOS",
        Key::ReplayInsiderClearRestart => "Clear & Reboot RePlayOS",
        Key::ReplayInsiderSaved => "RePlayOS insider token updated",
        Key::LinkPlayTitle => "Link Play",
        Key::LinkPlayHint => {
            "Play together across RePlay devices on the same network in games whose cores support Link Play. Set one device to Host and the others to Client. Changes apply immediately."
        }
        Key::LinkPlayConfigGuide => "RePlayOS Link Play configuration guide",
        Key::LinkPlayMode => "Mode",
        Key::LinkPlayDisabled => "Disabled",
        Key::LinkPlayHost => "Host",
        Key::LinkPlayClient => "Client",
        Key::LinkPlayAddress => "Host address",
        Key::LinkPlayAddressHint => "Required in client mode. Enter a host name or IP address.",
        Key::LinkPlayPort => "Port",
        Key::LinkPlayDiscovery => "LAN discovery",
        Key::LinkPlayDiscoveryHint => {
            "Advertise active hosts and allow clients to find them while the Link Play menu is open."
        }
        Key::LinkPlaySave => "Apply Link Play Settings",

        // Skin
        Key::MoreSkin => "Skin",
        Key::SkinTitle => "Skin",
        Key::SkinCurrent => "Current",
        Key::SkinHint => "Select a skin to apply it.",
        Key::SkinSync => "Sync with ReplayOS",
        Key::SkinSyncHint => "When enabled, the app skin follows the ReplayOS skin setting.",

        // WiFi configuration
        Key::WifiTitle => "Wi-Fi Configuration",
        Key::WifiSsid => "Network Name (SSID)",
        Key::WifiPassword => "Password",
        Key::WifiCountry => "Country Code",
        Key::WifiHidden => "Hidden Network",

        // NFS settings
        Key::NfsTitle => "NFS Share Settings",
        Key::NfsServer => "Server Address",
        Key::NfsShare => "Share Path",
        Key::NfsVersion => "NFS Version",

        // Settings (shared)
        Key::SettingsSave => "Save",
        Key::SettingsSaveRestart => "Save & Reboot RePlayOS",
        Key::SettingsSaving => "Saving...",
        Key::SettingsSaved => "Settings saved",
        Key::SettingsRestarting => "Rebooting...",
        Key::SettingsReplayRestartWarning => {
            "Rebooting RePlayOS stops any running game and briefly disconnects the device."
        }
        Key::SettingsReboot => "Reboot System",
        Key::SettingsRebooting => "Rebooting...",
        Key::SettingsDeviceOnlyDisabled => "Available only on the RePlayOS device.",
        Key::SettingsAdminOnlyDisabled => "Sign in as admin to change these settings.",
        Key::SettingsPasswordEnter => "Enter password",

        // Game detail page
        Key::GameDetailInfo => "Game Info",
        Key::GameDetailSystem => "System",
        Key::GameDetailFilename => "Filename",
        Key::GameDetailStorageSize => "Storage size",
        Key::GameDetailRomCapacity => "ROM capacity",
        Key::GameDetailFormat => "Format",
        Key::GameDetailReleased => "Released",
        Key::GameDetailOnePlayer => "1 player",
        Key::GameDetailPlayerRange => "1-{0} players",
        Key::MonthJanShort => "Jan",
        Key::MonthFebShort => "Feb",
        Key::MonthMarShort => "Mar",
        Key::MonthAprShort => "Apr",
        Key::MonthMayShort => "May",
        Key::MonthJunShort => "Jun",
        Key::MonthJulShort => "Jul",
        Key::MonthAugShort => "Aug",
        Key::MonthSepShort => "Sep",
        Key::MonthOctShort => "Oct",
        Key::MonthNovShort => "Nov",
        Key::MonthDecShort => "Dec",
        Key::GameDetailPlayers => "Players",
        Key::GameDetailRotation => "Orientation",
        Key::GameDetailParentRom => "Original Version",
        Key::GameDetailBoard => "Board",
        Key::GameDetailRetroAchievements => "RetroAchievements",
        Key::GameDetailRetroAchievementsNoCore => {
            "RePlay's emulator for this system doesn't support achievements"
        }
        Key::GameDetailGenre => "Genre",
        Key::GameDetailDeveloper => "Developer",
        Key::GameDetailPlaytime => "Play time",
        Key::GameSettingsTitle => "Video & Audio Settings",
        Key::GameSettingsHint => "For this game and screen.",
        Key::GameSettingsGameScope => "Game",
        Key::GameSettingsFolderScope => "Folder",
        Key::FolderSettingsHint => "For games in this folder on this screen.",
        Key::FolderSettingsSaved => "Folder settings saved",
        Key::RemoveFolderSettings => "Remove Folder Settings",
        Key::RemoveFolderSettingsConfirm => {
            "Remove settings for this folder and screen, including emulator options, and restart the game?"
        }
        Key::FolderSettingsRemoved => "Folder settings removed. Restarting the game.",
        Key::FolderSettingsAlreadyRemoved => "This folder has no saved settings",
        Key::FolderSettingsRemovedRefresh => {
            "Folder settings removed. Refresh after the game restarts."
        }
        Key::GameSettingsSystemScope => "System",
        Key::GameSettingsDefaultNotice => {
            "Default uses the global RePlayOS setting, not the System setting."
        }
        Key::SystemSettingsHint => "For this system and screen.",
        Key::SystemSettingsGameOverrideNotice => {
            "Game settings take priority. Folder and System settings are overridden."
        }
        Key::SystemSettingsFolderOverrideNotice => {
            "Folder settings take priority over System settings."
        }
        Key::SystemSettingsApply => "Apply",
        Key::SystemSettingsSaved => "System settings saved",
        Key::GameSettingsInherit => "Default",
        Key::GameSettingsOff => "Off",
        Key::GameSettingsAmbiscan => "Ambiscan",
        Key::GameSettingsAmbiscanFlat => "Flat",
        Key::GameSettingsAmbiscanRadial => "Radial",
        Key::GameSettingsAmbiscanSmart => "Smart",
        Key::GameSettingsIntegerScale => "Integer scale (LCD only)",
        Key::GameSettingsScaleVertical => "Vertical",
        Key::GameSettingsScaleHorizontal => "Horizontal",
        Key::GameSettingsScaleFull => "Full",
        Key::GameSettingsScaleFullOverscan => "Full overscan",
        Key::GameSettingsScaleVerticalOverscan => "Vertical overscan",
        Key::GameSettingsDisplayFilter => "Display filter",
        Key::GameSettingsAnalogFilter => "Analog filter",
        Key::GameSettingsFilterMaximum => "Maximum",
        Key::GameSettingsCrtTv => "CRT TV",
        Key::GameSettingsGridDark => "LCD grid dark",
        Key::GameSettingsLcdRgb => "LCD RGB",
        Key::GameSettingsLcdBgr => "LCD BGR",
        Key::GameSettingsLcdDmg => "LCD DMG",
        Key::GameSettingsGridLight => "LCD grid light",
        Key::GameSettingsRgb => "RGB",
        Key::GameSettingsSVideo => "S-Video",
        Key::GameSettingsComposite => "Composite",
        Key::GameSettingsDitherBlending => "Dither blending",
        Key::GameSettingsFilterLight => "Light",
        Key::GameSettingsFilterMedium => "Medium",
        Key::GameSettingsFilterStrong => "Strong",
        Key::GameSettingsGamma => "Gamma",
        Key::GameSettingsMonitorX => "Horizontal position",
        Key::GameSettingsMonitorY => "Vertical position",
        Key::GameSettingsVolume => "Volume",
        Key::GameSettingsResetAll => "Reset all",
        Key::RemoveAndRestart => "Remove and restart",
        Key::RemoveGameSettings => "Remove Game Settings",
        Key::RemoveGameSettingsConfirm => {
            "Remove all settings for this game, including emulator options, and restart? Unsaved progress may be lost."
        }
        Key::GameSettingsRemoved => "Game settings removed; restarting the game",
        Key::GameSettingsAlreadyRemoved => "This game has no saved settings",
        Key::GameSettingsRemovedRefresh => {
            "Game settings removed. Refresh this page after the game restarts."
        }
        Key::RemoveSystemSettings => "Remove System Settings",
        Key::RemoveSystemSettingsConfirm => {
            "Remove all settings for this system and screen, including emulator options, and restart the game? Unsaved progress may be lost."
        }
        Key::SystemSettingsRemoved => "System settings removed; restarting the game",
        Key::SystemSettingsAlreadyRemoved => "This system has no saved settings",
        Key::SystemSettingsRemovedRefresh => {
            "System settings removed. Refresh this page after the game restarts."
        }
        Key::GameSettingsApply => "Apply",
        Key::GameSettingsUnavailable => {
            "Settings are unavailable. Check the connection and try again."
        }
        Key::GameSettingsChanged => {
            "The running game changed. Settings were not applied; the panel has been refreshed."
        }
        Key::GameSettingsDisplayChanged => {
            "The display mode changed. Reload settings and try again."
        }
        Key::GameSettingsInvalid => {
            "Some setting values are invalid. Reload the settings and try again."
        }
        Key::LinkPlayApplied => "Link Play settings applied",
        Key::LinkPlayInvalidPort => "Port must be between 1 and 65535",
        Key::LinkPlayInvalidMode => "Select a valid Link Play mode",
        Key::LinkPlayInvalidAddress => "Enter a valid host name or IP address for client mode",
        Key::ReplaySettingsRestarting => "Settings saved; RePlayOS is rebooting…",
        Key::ReplaySettingsFailed => {
            "The request could not be completed. Check the connection and saved settings before retrying."
        }
        Key::ReplayInsiderInvalid => "Invalid insider token",
        Key::GameSettingsApplied => "Game settings applied",

        Key::GameDetailEmulation => "Compatibility",
        Key::GameDetailRawCategory => "MAME Category",
        Key::GameDetailMatureCategory => "Mature category",
        Key::GameDetailRegion => "Region",
        Key::GameDetailDescription => "Description",
        Key::GameDetailShowMore => "Show more",
        Key::GameDetailShowLess => "Show less",
        Key::GameDetailScreenshots => "Screenshots",
        Key::GameDetailTitleScreen => "Title Screen",
        Key::GameDetailInGame => "In-Game",
        Key::GameDetailVideos => "Videos",
        Key::GameDetailRemoveVideo => "Remove",
        Key::GameDetailFindTrailers => "Find Trailers",
        Key::GameDetailFindGameplay => "Find Gameplay",
        Key::GameDetailFind1cc => "Find 1CC",
        Key::GameDetailFindOnlineVideos => "Find online",
        Key::GameDetailNoResults => "No videos found",
        Key::GameDetailSearchError => "Video search unavailable. Paste URLs directly.",
        Key::GameDetailPinVideo => "Pin",
        Key::GameDetailResources => "Resources",
        Key::GameDetailManualsGuidesAndLinks => "Manuals, Guides & Links",
        Key::GameDetailSuggestedResources => "Suggested resources",
        Key::GameDetailAddResource => "Add or upload a resource",
        Key::GameDetailAddResourceSubmit => "Add",
        Key::GameDetailNoSavedResources => "No saved resources yet",
        Key::GameDetailShowAllResources => "Show all resources",
        Key::GameDetailResourceUrlPlaceholder => "Paste a video, guide, manual, or website URL",
        Key::GameDetailUserCaptures => "Your Captures",
        Key::GameDetailNoCaptures => {
            "Take screenshots during gameplay on your RePlayOS \u{2014} they'll appear here!"
        }
        Key::GameDetailViewAllCaptures => "View all",
        Key::GameDetailDeleteCapture => "Delete capture",
        Key::GameDetailDeleteCaptureConfirm => "Delete this capture?",
        Key::GameDetailManual => "Manual",
        Key::GameDetailNoManual => "No manual available",
        Key::GameDetailSuggestedManuals => "Suggested",
        Key::GameDetailAddManual => "Add a manual",
        Key::GameDetailManualUrlPlaceholder => "Paste a PDF or text manual URL",
        Key::GameDetailUploadManual => "Upload file",
        Key::GameDetailManualChooseFile => "Choose a PDF or text file first.",
        Key::GameDetailManualInvalidFileType => "Manual uploads must be PDF or text files.",
        Key::GameDetailManualUploadBrowserOnly => "Manual upload is not available here.",
        Key::GameDetailViewManual => "View",
        Key::GameDetailNoManualResults => "No manuals found",
        Key::GameDetailManualSaved => "Manual saved",
        Key::GameDetailResourceSaved => "Resource saved",
        Key::GameDetailResourceAlreadySaved => "This resource is already saved.",
        Key::GameDetailRemoveResource => "Remove resource",
        Key::GameDetailRemoveResourceConfirm => "Remove this saved resource?",
        Key::ManualConfirmDelete => "Delete?",
        Key::GameDetailLaunch => "Launch on TV",
        Key::GameDetailAlreadyPlaying => "Playing now",
        Key::GameDetailLaunching => "Launching...",
        Key::GameDetailLaunched => "Launched!",
        Key::GameDetailLaunchError => "Failed to launch",
        Key::GameDetailLaunchNotReplayos => "Not running on RePlayOS",
        Key::LaunchReplaceConfirm => "Launch {0} and replace {1}?",
        Key::GameDetailFavorite => "Favorite",
        Key::GameDetailUnfavorite => "Unfavorite",
        Key::GameDetailMoreActions => "More actions",
        Key::GameDetailConfirmDeleteSingle => "This will permanently delete this game ({0}).",
        Key::GameDetailConfirmDeleteMultiple => {
            "This will permanently delete {0} files ({1} total):\n{2}"
        }
        Key::GameDetailDeleteDirFiles => "{0} files",
        Key::GameDetailRegionalVariants => "Regional Variants",
        Key::GameDetailArcadeVersions => "Arcade Versions",
        Key::GameDetailTranslations => "Translations",
        Key::GameDetailHacks => "Hacks",
        Key::GameDetailSpecialVersions => "Special Versions",
        Key::GameDetailAlternateVersions => "Alternate Versions",
        Key::GameDetailAlsoAvailableOn => "Also Available On",
        Key::GameDetailRecommendations => "Recommendations",
        Key::GameDetailMoreLikeThis => "More Like This",
        Key::GameDetailMoreOnBoard => "More on this board",
        Key::GameDetailOtherVersions => "Other Versions",
        Key::GameDetailMoreInSeries => "More in this Series",
        Key::GameDetailMoreOfSeries => "More of {0}",
        Key::GameDetailPlayOrder => "Play Order",
        Key::GameDetailNotInLibrary => "not in library",
        Key::GameDetailNOfM => "{0} of {1}",
        Key::GameDetailChangeCover => "Change cover",
        Key::GameDetailChooseBoxart => "Choose Box Art",
        Key::GameDetailResetDefault => "Reset to Default",
        Key::GameDetailDownloading => "Downloading...",
        Key::GameDetailNoVariants => "No alternative covers found",
        Key::GameDetailPublisher => "Publisher",
        Key::GameDetailRating => "Rating",
        Key::GameDetailGameFaqsLink => "Look up on GameFAQs",
        Key::GameDetailShmupsWikiLink => "Strategy guide on Shmups Wiki",
        Key::GameDetailShmupsWikiVideoIndexLink => "Video index on Shmups Wiki",

        // Metadata management
        Key::MoreMetadata => "Game Library",
        Key::MetadataTitle => "Game Library",
        Key::MetadataDataSources => "Data Sources",
        Key::MetadataDescriptionsRatings => "Descriptions & Ratings",
        Key::MetadataNoData => "Not imported yet",
        Key::MetadataEntriesSummary => "entries",
        Key::MetadataDownloadingFile => "Downloading metadata...",
        Key::MetadataMatched => "matched",
        Key::MetadataDataManagement => "Data Management",
        Key::MetadataBuildingIndex => "Building ROM index...",
        Key::MetadataParsingXml => "Parsing XML...",
        Key::MetadataImportComplete => "Import complete",
        Key::MetadataImportFailed => "Import failed",
        Key::MetadataProcessed => "processed",
        Key::MetadataSystemOverview => "System Overview",

        // Thumbnails
        Key::MetadataThumbnailsLibretro => "Thumbnails (libretro)",
        Key::MetadataThumbnailSummary => "boxart",
        Key::MetadataThumbnailSnaps => "snaps",
        Key::MetadataThumbnailOnDisk => "on disk",
        Key::MetadataThumbnailIndexSummary => "available across",
        Key::MetadataThumbnailSystems => "systems",
        Key::MetadataThumbnailStop => "Stop",
        Key::MetadataThumbnailCancelling => "Cancelling...",
        Key::MetadataThumbnailPhaseIndexing => "Fetching list...",
        Key::MetadataThumbnailPhaseDownloading => "Downloading...",
        Key::MetadataThumbnailComplete => "Update complete",
        Key::MetadataThumbnailFailed => "Update failed",
        Key::MetadataThumbnailCancelled => "Update cancelled",
        Key::MetadataThumbnailDownloaded => "downloaded",
        Key::MetadataThumbnailIndexed => "indexed",

        // Game library
        Key::MetadataRebuildGameLibrary => "Rebuild Game Library",
        Key::MetadataRebuildingGameLibrary => "Rebuilding...",
        Key::MetadataConfirmRebuildGameLibrary => {
            "Rebuild the game library? This re-scans all games from disk."
        }
        Key::MetadataRescanGameLibrary => "Rescan Library",
        Key::MetadataRescanningGameLibrary => "Rescanning...",
        Key::MetadataRescanGameLibraryHint => {
            "Pick up newly added ROMs without waiting. NFS auto-detection runs on a delay."
        }
        Key::MetadataBannerRebuildingLibrary => "Rebuilding library...",
        Key::MetadataBannerRescanningLibrary => "Rescanning library...",
        Key::MetadataBannerEnrichingLibrary => "Enriching library...",
        Key::MetadataBannerUpdatingMediaStats => "Updating media stats...",
        Key::MetadataProgressVerbRebuilding => "Rebuilding",
        Key::MetadataProgressVerbRescanning => "Rescanning",
        Key::MetadataProgressVerbEnriching => "Enriching",
        Key::MetadataProgressLibraryScanning => "Scanning game library",
        Key::MetadataProgressLibraryEnriching => "Enriching game library",

        // Advanced data management
        Key::MetadataAdvancedActions => "Advanced",
        Key::MetadataExportCsv => "Export metadata (CSV)",
        Key::MetadataExportCsvAllSystems => "All systems",
        Key::MetadataExportCsvDownload => "Download",
        Key::MetadataExportCsvPreparing => "Preparing...",
        Key::MetadataExportCsvHint => {
            "One row per game with its metadata and any gaps — for maintaining ROM packs or upstream sources."
        }

        // Data management
        Key::MetadataClearImages => "Clear Downloaded Images",
        Key::MetadataClearedImages => "Images cleared",
        Key::MetadataConfirmClearImages => "Delete all downloaded box art and screenshots?",
        Key::MetadataCleanupOrphans => "Cleanup Orphaned Images",
        Key::MetadataCleaningOrphans => "Cleaning up...",
        Key::MetadataConfirmCleanupOrphans => {
            "Delete images and metadata for ROMs that no longer exist?"
        }
        Key::MetadataClearIndex => "Clear Thumbnail Index",
        Key::MetadataIndexCleared => "Thumbnail index cleared",
        Key::MetadataConfirmClearIndex => {
            "Delete the thumbnail index? It can be rebuilt by clicking Update."
        }
        Key::MetadataClearMetadata => "Clear Metadata",
        Key::MetadataMetadataCleared => "Metadata cleared",
        Key::MetadataConfirmClearMetadata => "Delete all game descriptions and ratings?",

        // Built-in metadata
        Key::MetadataBuiltin => "Built-in Game Data",
        Key::MetadataBuiltinArcadeSummary => "entries, MAME",
        Key::MetadataBuiltinConsoleSummaryEntries => "ROM entries across",
        Key::MetadataBuiltinConsoleSummarySystems => "systems",
        Key::MetadataBuiltinWikidataEntries => "Wikidata series entries across",
        Key::MetadataBuiltinWikidataSeries => "series",
        Key::MetadataBuiltinManualLinks => {
            "manual links from MiSTer Manual Downloader and Retrokit"
        }
        Key::MetadataBuiltinGuideLinks => "Shmups Wiki guide/video links",
        Key::MetadataBuiltinHint => {
            "Names, genres, developers, publishers, player counts, manual links, guide links, and other metadata compiled into the app. No import needed."
        }

        // Library summary cards
        Key::MetadataSummaryTotalGames => "Total Games",
        Key::MetadataSummaryEnrichment => "Enrichment",
        Key::MetadataSummaryCoOp => "Co-op Games",
        Key::MetadataSummaryYearSpan => "Year Span",
        Key::MetadataSummaryLibrarySize => "Library Size",
        Key::MetadataSummarySystems => "Systems",
        Key::MetadataSummaryStorage => "Storage",
        Key::MetadataSummaryDownloadedArt => "Downloaded Art",
        Key::MetadataSummaryPlaytime => "Play Time",
        Key::MetadataSummarySessionPlaytime => "This Session",
        Key::MetadataSummaryWeekPlaytime => "This Week",
        Key::MetadataSummaryGamesPlayed => "Games Played",
        Key::MetadataSummaryLongestSession => "Longest Session",
        Key::PlaytimeUnavailable => "Not available",

        // System accordion rows
        Key::MetadataSystemCoverage => "coverage",
        Key::MetadataRowGenre => "Genre",
        Key::MetadataRowDeveloper => "Developer",
        Key::MetadataRowPublisher => "Publisher",
        Key::MetadataRowReleaseDate => "Release Date",
        Key::MetadataRowRating => "Rating",
        Key::MetadataRowDescription => "Description",
        Key::MetadataRowBoxArt => "Box Art",
        Key::MetadataRowScreenshots => "Screenshots",
        Key::MetadataRowTitleScreens => "Title Screens",
        Key::MetadataRowManuals => "Manuals",
        Key::MetadataRowVideos => "Videos",
        Key::MetadataRowPlaytime => "Play time",
        Key::MetadataRowDownloadedMedia => "Downloaded media:",
        Key::MetadataRowRegions => "Regions:",
        Key::MetadataRowGenreGroups => "Genres:",
        Key::MetadataRowPlayers => "Players:",
        Key::MetadataRowStats => "Stats:",
        Key::MetadataStatsRefreshing => "refreshing",
        Key::MetadataStatsStale => "stale",
        Key::MetadataStatsFailed => "failed",
        Key::MetadataRowUnique => "unique",
        Key::MetadataRowClones => "clones",
        Key::MetadataRowHacks => "hacks",
        Key::MetadataRowTranslations => "trans",
        Key::MetadataRowHomebrew => "homebrew",
        Key::MetadataRowUnlicensed => "unlicensed",
        Key::MetadataRowSpecial => "special",
        Key::MetadataRowVerified => "Verified games",
        Key::MetadataRowRetroAchievements => "RetroAchievements",
        Key::MetadataRowNoRetroAchievements => "RetroAchievements not supported",
        Key::MetadataRowRetroAchievementsNoCore => {
            "RetroAchievements not earnable on RePlay's emulator"
        }
        Key::MetadataRowCoOp => "co-op",
        Key::MetadataRowDrivers => "Drivers:",
        Key::MetadataDriverWorking => "working",
        Key::MetadataDriverImperfect => "imperfect",
        Key::MetadataDriverPreliminary => "preliminary",
        Key::MetadataDriverUnknown => "unknown",
        Key::MetadataExpandAll => "Expand all",
        Key::MetadataCollapseAll => "Collapse all",

        Key::MetadataAttribution => "Attribution",
        Key::MetadataAttributionText => {
            "Game metadata from TheGamesDB, No-Intro, and libretro-database. Descriptions and ratings from LaunchBox. Box art and screenshots from libretro-thumbnails. Series data from Wikidata (CC0). Manual links from MiSTer Manual Downloader and Retrokit; PDFs are downloaded only when saved. Data is stored locally for offline use."
        }

        // Logs
        Key::MoreLogs => "System Logs",
        Key::LogsTitle => "System Logs",
        Key::LogsRefresh => "Refresh",
        Key::LogsCopy => "Copy",
        Key::LogsCopied => "Logs copied",
        Key::LogsSourceAll => "All Services",
        Key::LogsSourceCompanion => "Replay Control",
        Key::LogsSourceReplay => "RePlayOS UI",
        Key::LogsEmpty => "No logs available for this source.",
        Key::LogsReplayUnavailable => {
            "RePlayOS does not save its logs on this device, so none can be shown here."
        }
        Key::LogsLevelTitle => "Replay Control log level",
        Key::LogsLevelInfo => "Info",
        Key::LogsLevelDebug => "Debug",
        Key::LogsLevelError => "Error",
        Key::LogsLevelWarn => "Warning",
        Key::LogsLevelDisabled => "Disabled",
        Key::LogsLevelUnknown => "Unknown",
        Key::LogsLevelRestartHint => {
            "Saving restarts Replay Control to apply the change, and the page will reconnect. A game running on the TV is not affected."
        }
        Key::LogsLevelSaveRestart => "Save & Restart",
        Key::LogsLevelRestarting => "Saved — restarting, reconnecting…",
        Key::LogsReplayLevelTitle => "RePlayOS UI log level",
        Key::LogsReplayLevelPrefix => "Level",
        Key::LogsReplayLevelHint => {
            "Change this on the TV: SYSTEM \u{2192} LOG LEVEL. A reboot may be needed for it to take effect."
        }
        Key::LogsReplayLevelUnavailable => "Unavailable",

        // Search
        Key::SearchPlaceholder => "Search all games...",
        Key::SearchTooShort => "Enter at least two characters, excluding spaces.",
        Key::SearchNoResults => "No results found",
        Key::SearchResultsSummary => "results across",
        Key::SearchSystems => "systems",
        Key::SearchAddFilter => "+ Add filter",
        Key::SearchSystemsHint => "Find a system",
        Key::SearchFilterPrefix => "Filter",
        Key::SearchFilterRemove => "Remove filter",
        Key::SearchGamesOn => "Games on",
        Key::SearchOtherBoards => "Other arcade boards matching",
        Key::SearchBrowsingGenre => "Browsing all",
        Key::SearchGamesBy => "Games by",
        Key::SearchRandomMatch => "Random match",
        Key::SearchRandomGame => "Random Game",
        Key::ShowFeaturedSaves => "Show save slots for the last played game and latest favourite",
        Key::MyPlaylists => "My Playlists",
        Key::SaveSearch => "Save search",
        Key::SearchName => "Search name",
        Key::SearchEdit => "Edit search",
        Key::SearchClear => "Clear all",
        Key::SearchSaved => "Search saved",
        Key::PlaylistSaveError => "Couldn’t save changes. Check your storage and try again.",
        Key::SmartPlaylistHint => "Creates a Smart Playlist that follows your library.",
        Key::SearchDelete => "Delete this playlist? Your games and favourites will stay.",
        Key::SearchRecentSearches => "Recent Searches",
        Key::SearchOtherDevelopers => "Other developers matching",

        // Filters
        Key::FilterYears => "Release year",
        Key::YearStart => "From",
        Key::YearEnd => "To",
        Key::YearDecade => "{0}s",
        Key::SearchExclusions => {
            "Hide hacks, betas, clones and translations by default in new searches"
        }
        Key::SearchDuo => "Couch co-op",
        Key::SearchParty => "Player two, press start!",
        Key::SearchHunt => "Trophy hunt",
        Key::SearchOriginals => "Originals",
        Key::SearchEmptySaved => "Add a game or save a search to get started.",
        Key::FilterHideHacks => "Hide Hacks",
        Key::FilterGenreAll => "All Genres",
        Key::FilterHideTranslations => "Hide Translations",
        Key::FilterHideBetas => "Hide Betas",
        Key::FilterHideClones => "Hide Clones",
        Key::FilterMultiplayer => "Multiplayer",
        Key::FilterCoOp => "Co-op",
        Key::FilterHasAchievements => "Has achievements",
        Key::FilterRatingAny => "Any Rating",

        // Developer page
        Key::DeveloperNoGames => "No games found for this developer",
        Key::DeveloperAllSystems => "All",

        // Board page
        Key::BoardNoGames => "No games found on this arcade board",

        // Metadata busy/scanning banners
        Key::MetadataBusyBanner => {
            "Metadata update in progress \u{2014} some info may be temporarily unavailable"
        }
        Key::MetadataBannerFetchingGameMetadata => "Fetching game metadata...",
        Key::MetadataBannerAlreadyUpToDate => "Already up to date",

        // Common
        Key::CommonLoading => "Loading...",
        Key::CommonLoadingReplayControl => "Loading Replay Control...",
        Key::CommonError => "Error",
        Key::CommonSeeAll => "See all",
        Key::CommonSystems => "Systems",
        Key::CommonYes => "Yes",
        Key::CommonClearing => "Clearing...",
        Key::CommonUpdating => "Updating...",
        Key::CommonUpdate => "Update",
        Key::CommonSearching => "Searching...",
        Key::CommonCancel => "Cancel",
        Key::CommonDelete => "Delete",
        Key::CommonRename => "Rename",
        Key::ScummVmArchiveRename => {
            "Renaming a ScummVM archive disconnects it from its saved game data."
        }
        Key::CommonActions => "Actions",
        Key::CommonSave => "Save",

        // Recommendation section / discover pill titles
        Key::SpotlightBestGenre => "Best {0}",
        Key::SpotlightBestOf => "Best of {0}",
        Key::SpotlightGamesBy => "Games by {0}",
        Key::SpotlightHiddenGems => "Hidden Gems",
        Key::SpotlightTopRated => "Top Rated",
        Key::SpotlightRediscover => "Rediscover Your Library",
        Key::SpotlightBecauseYouLove => "Because You Love {0}",
        Key::SpotlightMoreFrom => "More from {0}",
        Key::PillClassics => "{0}s Classics",
        Key::PillBestOf => "Best of {0}",
        Key::PillGamesBy => "Games by {0}",
        Key::PillMultiplayer => "Multiplayer",
        Key::PillCoOp => "Co-op Games",
        Key::PillBoard => "More {0}",
        Key::SpotlightCoOp => "Co-op Games",
        Key::SpotlightBoard => "Games on {0}",

        // Analytics
        Key::AnalyticsTitle => "Anonymous usage statistics",
        Key::AnalyticsDescription => {
            "Help improve Replay Control by sending anonymous install statistics"
        }
        Key::AnalyticsSaved => "Preference saved",
        Key::AnalyticsWhatSent => "What data is sent?",
        Key::AnalyticsFieldInstallId => "Random install ID (not tied to you or your device)",
        Key::AnalyticsFieldVersion => "App version",
        Key::AnalyticsFieldReplayOsVersion => "RePlayOS version (when available)",
        Key::AnalyticsFieldArch => "CPU architecture",
        Key::AnalyticsFieldChannel => "Update channel",
        Key::AnalyticsNotCollected => {
            "Not collected: IP addresses, game library, usage patterns, or any personal information."
        }

        // Updates
        Key::MoreSectionUpdates => "Updates",
        Key::UpdateAvailable => "Version {0} is available",
        Key::UpdateViewRelease => "View on GitHub",
        Key::UpdateWhatsNew => "What's new",
        Key::UpdateShowBetas => "Show beta releases",
        Key::UpdateBetaTag => "Beta",
        Key::UpdateChangelogError => "Couldn't load the changelog.",
        Key::UpdateSkipConfirmTitle => "Skip this version?",
        Key::UpdateSkipConfirmMessage => {
            "You won't be reminded about version {0} again until a newer one is released."
        }
        Key::UpdateSkip => "Skip this version",
        Key::ContainerUpdate => {
            "Pull the new image and recreate the container to update Replay Control."
        }
        Key::DownloadFlatpak => "Download Flatpak",
        Key::UpdateNow => "Update Now",
        Key::UpdateCheckButton => "Check for Updates",
        Key::UpdateChecking => "Checking...",
        Key::ExternalUpdateChannel => {
            "This changes update notices. Your Flatpak remote or container image stays the same."
        }
        Key::UpdateEarlyAccess => "Early access",
        Key::UpdateEarlyHint => "Get new releases before they’re public.",
        Key::UpdateJoinBeta => "Join beta testing",
        Key::UpdateBetaHint => "Try experimental changes and share feedback. Betas may have bugs.",
        Key::UpdateCurrentVersion => "Current version: v{0} ({1})",
        Key::UpdateUpToDate => "Up to date",
        Key::UpdateDownloading => "Downloading update...",
        Key::UpdateRestarting => "Restarting Replay Control...",
        Key::UpdateFailed => "Update failed",
        Key::UpdateDoNotNavigate => "Please do not close or navigate away from this page",
        Key::UpdateReloadingIn => "Reloading in {0} seconds...",
        Key::UpdateWaitingForServer => "Waiting for server...",
        Key::UpdateBackToSettings => "Back to settings",
        Key::UpdateComplete => "Update complete",
        Key::UpdateContinue => "Continue",
        Key::UpdatePageTitle => "Updating Replay Control",

        // Setup checklist (first-run)
        Key::SetupWelcome => "Welcome to Replay Control!",
        Key::SetupKicker => "SETUP",
        Key::SetupProgress => "Setup progress",
        Key::SetupFailed => "Failed",
        Key::SetupCancelled => "Cancelled",
        Key::SetupNetNotConfigured => "RePlayOS Net Control is not configured",
        Key::SetupNetPendingRestart => "RePlayOS is still restarting",
        Key::SetupNetUnauthorized => "RePlayOS rejected the Net Control code",
        Key::SetupNetUnsupported => "This RePlayOS version does not support remote control",
        Key::SetupIntro => {
            "Get the most out of your library and connect Replay Control to RePlayOS."
        }
        Key::SetupStandaloneIntro => "Finish setting up your game library.",
        Key::SetupStorageTitle => "Choose your game library folder",
        Key::SetupStorageHint => "ROMs and library artwork stay with the selected storage folder",
        Key::SetupMetadataTitle => "Download metadata sources",
        Key::SetupMetadataHint => {
            "Adds game descriptions, ratings, release dates, and automatic box art"
        }
        Key::SetupReplayosTitle => "Enable RePlayOS integration",
        Key::SetupReplayosHint => {
            "Enables RePlayOS Net Control, restarts RePlayOS, and reads the Net Control code so you do not need to do anything."
        }
        Key::SetupPasswordTitle => "Change the default device password",
        Key::SetupPasswordHint => {
            "Keeps admin access private. Recommended if the RePlayOS root password is still the default."
        }
        Key::SetupSkip => "Skip",
        Key::SetupDismiss => "Dismiss",
        Key::SetupComplete => "Setup complete!",
        Key::SetupInProgress => "In progress\u{2026}",
        Key::SetupBusyHint => {
            "Setup actions pause while another library task is running. Wait for it to finish, then continue."
        }
        Key::SetupStart => "Start",
        Key::SetupDone => "Done",

        Key::SetupReplayosManualLink => "or enter the code manually",

        Key::ReplayOsSettingsTitle => "RePlayOS",
        Key::ReplayOsConnectionTitle => "Connection",
        Key::ReplayOsActionsTitle => "Actions",
        Key::ReplayOsConnectedHint => {
            "These controls require RePlayOS Net Control to be connected."
        }
        Key::ReplayOsMessageTitle => "On-screen message",
        Key::ReplayOsMessagePlaceholder => "Message shown on the TV",
        Key::ReplayOsMessageSend => "Send message",
        Key::ReplayOsMessageClear => "Clear message",
        Key::ReplayOsDurationSaveFailed => {
            "Could not save the message duration. The previous value has been restored."
        }
        Key::ReplayOsRestartGame => "Restart current game",
        Key::ReplayOsRestartGameConfirm => "Restart the current game?",
        Key::ReplayOsDeviceTitle => "Device",
        Key::ReplayOsDeviceHint => "These actions affect the whole RePlayOS device.",
        Key::ReplayOsPowerOff => "Power off",
        Key::ReplayOsPowerOffConfirm => "Power off the RePlayOS device?",
        Key::ReplayOsRebootConfirm => "Reboot the RePlayOS device?",
        Key::ReplayOsModeTitle => "Mode",
        Key::ReplayOsDataLocationTitle => "Data location",
        Key::ReplayOsDataLocationStorage => "ROM storage",
        Key::ReplayOsDataLocationLocalSd => "Local SD card",
        Key::ReplayOsDataLocationHint => {
            "RePlayOS stores saves, save states, and captures here. Change this setting on the TV."
        }
        Key::ReplayOsKioskMode => "Kiosk mode",
        Key::ReplayOsKioskHint => {
            "Limits the TV interface so guests cannot change system settings."
        }
        Key::ReplayApiStatusConnected => "Connected to {0}",
        Key::ReplayApiStatusNotConnected => "Not connected",
        Key::ReplayApiStatusRestarting => "RePlayOS is restarting…",
        Key::ReplayApiStatusUnauthorized => {
            "The Net Control code stopped working — it may have been reset on the TV"
        }
        Key::ReplayApiStatusUnsupported => {
            "Remote control requires a newer RePlayOS — update RePlayOS on the TV"
        }
        Key::ReplayApiStatusError => "Could not reach RePlayOS",
        Key::ReplayApiCheckAgain => "Check again",
        Key::ReplayApiAutoTitle => "Automatic setup",
        Key::ReplayApiAutoButton => "Enable automatically",
        Key::ReplayApiAutoHint => {
            "Turns on Net Control and restarts RePlayOS: the TV returns to the menu and any running game stops. RePlayOS must be set to the storage where your games live."
        }
        Key::ReplayApiManualTitle => "Manual setup",
        Key::ReplayApiManualStep1 => "On the TV, open SYSTEM > OPTIONS and enable NET CONTROL",
        Key::ReplayApiManualStep2 => "Open SYSTEM > INFORMATION and read the NET CONTROL CODE",
        Key::ReplayApiManualStep3 => "Enter the code here",
        Key::ReplayApiConnect => "Connect",
        Key::ReplayApiConnecting => "Connecting…",
        Key::ReplayApiReenterCode => "Re-enter code",
        Key::ReplayApiSetUpAgain => "Set up again",

        Key::NowPlayingLabelPlaying => "Playing",
        Key::NowPlayingLabelPaused => "Paused",
        Key::NowPlayingLabelHalted => "Halted",
        Key::NowPlayingLabelInMenu => "Playing (on menu)",
        Key::NowPlayingDisc => "Disc {0}/{1}",
        Key::PlayerControlScreenshot => "Screenshot",
        Key::PlayerControlHalt => "Halt",
        Key::PlayerControlMute => "Mute",
        Key::PlayerControlVolumeDown => "Vol -",
        Key::PlayerControlVolumeUp => "Vol +",
        Key::PlayerControlReset => "Reset",
        Key::PlayerControlResetConfirm => "Reset the running game?",
        Key::PlayerControlSaveStates => "Save states",
        Key::PlayerControlMore => "More",
        Key::SaveStatesSlot => "Slot",
        Key::SaveStatesEmpty => "Empty",
        Key::SaveStatesSaved => "Saved",
        Key::SaveStatesJustNow => "just now",
        Key::SaveStatesMinutesAgo => "{0} min ago",
        Key::SaveStatesStatusPreview => "status not loaded",
        Key::SaveStatesNoScreenshot => "No screenshot",
        Key::SaveStatesPreviousSlot => "Previous slot",
        Key::SaveStatesNextSlot => "Next slot",
        Key::SaveStatesSave => "Save state",
        Key::SaveStatesLoad => "Load state",
        Key::SaveStatesOverwriteTitle => "Overwrite save state?",
        Key::SaveStatesOverwriteBody => "{0} already has a save. Saving now will replace it.",
        Key::SaveStatesLoadTitle => "Load save state?",
        Key::SaveStatesLoadBody => "Loading {0} will replace the current game state.",

        // Status banners
        Key::CorruptionLibraryCorrupt => "Library database is corrupt.",
        Key::CorruptionRebuild => "Rebuild",
        Key::CorruptionUserDataCorrupt => "User data is corrupt. Some data may be lost.",
        Key::CorruptionRestoreBackup => "Restore from backup",
        Key::CorruptionReset => "Reset",
        Key::CorruptionResetLoseData => "Reset (lose data)",
        Key::AssetHealthCatalogOutOfDate => {
            "Catalog out of date. Reinstall Replay Control to refresh game metadata."
        }
        Key::RomWatcherStopped => {
            "ROM auto-detection is not running. Use manual rescan or restart Replay Control to detect newly added ROMs."
        }
        Key::StorageUnavailable => {
            "Configured storage {0} is not available.{1} Insert the device or change the storage selection in RePlayOS settings."
        }
        Key::StorageFallback => " Using {0} as fallback.",
        Key::StorageProblem => {
            "Storage problem: {0}. Replay Control is still using the last active storage if one is available."
        }
    }
}
