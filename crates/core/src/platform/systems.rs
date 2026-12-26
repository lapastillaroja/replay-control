use serde::Serialize;

/// A supported RePlayOS system (console, arcade, computer, or handheld).
#[derive(Debug, Clone, Copy, Serialize)]
pub struct System {
    pub folder_name: &'static str,
    /// Local manuals folder override, for systems that pool their manuals
    /// into one shared `<storage>/manuals/<folder>/` dir: the arcade sets
    /// share "arcade", DOS and ScummVM share "pc". `None` — the default —
    /// means manuals live under the system's own `folder_name`. Resolve via
    /// [`System::manuals_folder`] / [`manual_folder_name`]. (Manual *source*
    /// keys are separate per-source fields — see
    /// [`Self::retrokit_manuals_folder`].)
    #[serde(skip)]
    pub shared_manuals_folder: Option<&'static str>,
    /// Folder key in the retrokit-manuals source (the Archive.org collection
    /// layout), used by catalog builds to ingest its per-folder TSVs and by
    /// the legacy manuals-layout migration (local manuals historically lived
    /// under these names). `None` means the source has no manuals for the
    /// system. A source property, unrelated to the local manuals layout.
    #[serde(skip)]
    pub retrokit_manuals_folder: Option<&'static str>,
    /// No-Intro CRC identification rule for cart-shaped files, or `None` for
    /// systems that aren't CRC-identified (disc-based, folder/computer images
    /// beyond the listed formats, arcade romsets — those identify by other
    /// means; see `rom_hash` in core-server).
    #[serde(skip)]
    pub cart_hash: Option<CartHashRule>,
    /// Runtime RetroAchievements hash recipe, or `None` when no runtime hash
    /// is needed (whole-file carts match by No-Intro md5 at catalog build;
    /// other systems have no RA hashing wired up).
    #[serde(skip)]
    pub rc_hash_kind: Option<RcHashKind>,
    /// No-Intro DAT filenames ingested by catalog builds for this system's
    /// `canonical_game`/`rom_entry` rows. Empty means no DAT ingestion.
    #[serde(skip)]
    pub nointro_dats: &'static [&'static str],
    /// TheGamesDB platform ids providing catalog metadata (year, genre,
    /// developer, ratings, release dates). Empty means no TGDB source.
    #[serde(skip)]
    pub tgdb_platform_ids: &'static [u32],
    /// MiSTer Manual Downloader repo keys (the `manualsdb-*` CSVs) ingested
    /// by catalog builds as manual resources. Empty means no MiSTer source.
    #[serde(skip)]
    pub mister_manual_repos: &'static [&'static str],
    pub display_name: &'static str,
    pub manufacturer: &'static str,
    pub category: SystemCategory,
    pub extensions: &'static [&'static str],
    /// Short abbreviation for compact display (e.g., "SNES", "MD", "PS1").
    pub abbreviation: &'static str,
    /// CSS hex color for box-art placeholder backgrounds, inspired by original branding.
    pub placeholder_color: &'static str,
    /// LaunchBox platform names that map to this system folder.
    /// Used by the LaunchBox XML import to match games to systems.
    /// Empty slice means no LaunchBox mapping (system won't get LaunchBox metadata).
    #[serde(skip)]
    pub launchbox_platforms: &'static [&'static str],
    /// Hidden from UI-facing lists.
    ///
    /// True for utility cores (e.g., Alpha Player video player) whose "ROMs" are
    /// media files rather than games and don't fit the game-centric UI (metadata,
    /// box art, "games" labels).
    #[serde(skip)]
    pub hidden: bool,
    /// Display ROM sizes in Megabit (Mbit/Kbit) rather than the default KB/MB/GB.
    ///
    /// True for cartridge-based and arcade ROM-chip systems whose original
    /// packaging and marketing used Megabit units:
    /// - Nintendo carts: "8 MEGABIT" on Super Mario World, "64 Mbit" on Mario 64
    /// - Sega carts: "16 MEGA" on Sonic 3, "24 MEGA" on Phantasy Star IV
    /// - SNK Neo Geo: "330 MEGA" on KOF labels (largest cartridges ever made)
    /// - Arcade ROM-chip boards: "CPS2: 160 Mbit"
    ///
    /// False for disc-based (PSX, Saturn, DC, CD), flash/GD-ROM-based arcade
    /// hardware (Naomi/Atomiswave), and modern handhelds (DS uses MB).
    #[serde(skip)]
    pub uses_megabit: bool,
    /// libretro-thumbnails repository names (primary first).
    ///
    /// Multiple repos are tried in order during import, so ROMs not found in
    /// the primary repo can be matched against fallback repos. Empty slice means
    /// no thumbnail source is known for this system.
    #[serde(skip)]
    pub thumbnail_repos: &'static [&'static str],
    /// Whether the library resolves RetroAchievements for this system, so the
    /// metadata page shows RA coverage (a %, even 0%) rather than an
    /// "unsupported" note. True for the carts/discs carried in the catalog
    /// `ra_hash` table (discs resolve at scan time via boot-file rc_hash) and
    /// every arcade board (Neo Geo included, matched by romset md5).
    ///
    /// False for systems we don't match RA for — both those RA genuinely has no
    /// console for (Amiga, C64, DOS, X68000, …) and a few RA *does* cover but we
    /// don't yet ingest (Atari, PC Engine HuCard, Neo Geo Pocket, DS). Reflects
    /// our pipeline's capability, not RA's full console list.
    #[serde(skip)]
    pub has_retroachievements: bool,
    /// Whether RePlayOS's emulator *core* for this system supports RetroAchievements
    /// at all. Orthogonal to [`Self::has_retroachievements`]: that flag is about
    /// whether *our* pipeline resolves an `ra_id`; this flag is about whether the
    /// *device's* core can award achievements. Only meaningful (and only consulted)
    /// when `has_retroachievements` is also true — for everything else it is `false`.
    ///
    /// The determinant is the specific core RePlayOS ships (`/opt/replay/cores/
    /// cores.cfg`), checked against RA's supported/unsupported core lists. `false`
    /// for the cores that fundamentally can't do RA (won't change unless RePlay swaps
    /// cores): `sony_psx` (pcsx_rearmed — on RA's unsupported list), `nec_pcecd`
    /// (mednafen_pce doesn't expose PCE-CD RAM), `arcade_mame` / `arcade_mame_2k3p`
    /// (MAME cores — RA arcade is FBNeo only), and `arcade_stv` (mednafen_stv not an
    /// RA core).
    ///
    /// RePlayOS 2.0.53 fixed the frontend dependency that prevented CHD images
    /// from working with RetroAchievements. Format support and whether an exact
    /// game hash matches an RA set remain separate from this core capability.
    #[serde(skip)]
    pub core_supports_retroachievements: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SystemCategory {
    Arcade,
    Console,
    Computer,
    Handheld,
    Utility,
}

/// No-Intro CRC identification rule for cartridge-shaped ROM files.
/// Carried per system as [`System::cart_hash`]; the streaming hasher and
/// eligibility checks live in `replay_control_core_server::rom_hash`.
#[derive(Debug, Clone, Copy)]
pub struct CartHashRule {
    /// File extensions (lowercase) streamed for CRC matching.
    pub extensions: &'static [&'static str],
    /// Lowercased filename markers that exclude a file despite its extension
    /// (e.g. "sega cd 32x" disc images inside the 32x folder).
    pub excluded_name_markers: &'static [&'static str],
}

/// Runtime RetroAchievements hash recipe for a system's ROMs, carried per
/// system as [`System::rc_hash_kind`].
///
/// Cart variants hash ROM bytes at scan time; most whole-file carts also join
/// their RA hash through No-Intro at catalog build. Virtual Boy hashes at scan
/// time too, so homebrew and hacks absent from No-Intro can still match RA.
/// Disc variants read the boot file / disc structures. The recipe
/// implementations live in `replay_control_core_server::{rom_hash,
/// rc_hash_disc}`; this enum is only the per-system dispatch key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RcHashKind {
    Nes,
    Snes,
    N64,
    VirtualBoy,
    Psx,
    /// PSP UMD image: `PSP_GAME/PARAM.SFO` + `PSP_GAME/SYSDIR/EBOOT.BIN`
    /// hashed together (`.pbp` files hash as a whole file instead).
    Psp,
    /// Shared by Sega CD (Mega-CD) and Saturn — one recipe accepts both magics.
    SegaCd,
    Dreamcast,
    ThreeDo,
    PceCd,
    NeoGeoCd,
    JaguarCd,
    GameCube,
    Wii,
    Ps2,
}

impl RcHashKind {
    /// Header carts whose rc_hash is computed from ROM bytes at scan time.
    pub fn is_cart(self) -> bool {
        matches!(self, Self::Nes | Self::Snes | Self::N64 | Self::VirtualBoy)
    }

    /// Disc systems whose rc_hash reads the boot file / disc structures.
    pub fn is_disc(self) -> bool {
        !self.is_cart()
    }
}

/// All systems supported by RePlayOS, mapped from the actual folder names
/// found on the SD card / USB drive.
pub static SYSTEMS: &[System] = &[
    System {
        folder_name: "arcade_fbneo",
        shared_manuals_folder: Some("arcade"),
        retrokit_manuals_folder: Some("arcade"),
        cart_hash: None,
        rc_hash_kind: None,
        nointro_dats: &[],
        tgdb_platform_ids: &[],
        mister_manual_repos: &[],
        display_name: "Arcade (FBNeo)",
        manufacturer: "Various",
        category: SystemCategory::Arcade,
        abbreviation: "FBN",
        placeholder_color: "#1a1a2e",
        extensions: &["zip"],
        launchbox_platforms: &["Arcade"],
        hidden: false,
        uses_megabit: true,
        // FBNeo primary, MAME fallback — each libretro-thumbnails repo has
        // some box arts the other lacks, so two-repo lookup is intentional.
        thumbnail_repos: &["FBNeo - Arcade Games", "MAME"],
        has_retroachievements: true,
        core_supports_retroachievements: true,
    },
    System {
        folder_name: "arcade_mame",
        shared_manuals_folder: Some("arcade"),
        retrokit_manuals_folder: Some("arcade"),
        cart_hash: None,
        rc_hash_kind: None,
        nointro_dats: &[],
        tgdb_platform_ids: &[],
        mister_manual_repos: &[],
        display_name: "Arcade (MAME)",
        manufacturer: "Various",
        category: SystemCategory::Arcade,
        abbreviation: "MAME",
        placeholder_color: "#1a1a2e",
        extensions: &["zip"],
        launchbox_platforms: &["Arcade"],
        hidden: false,
        uses_megabit: true,
        // MAME primary, FBNeo fallback — inverse of arcade_fbneo, same reason.
        // libretro-thumbnails uses display names as filenames, so the manifest
        // builder translates MAME codenames via arcade_db.
        thumbnail_repos: &["MAME", "FBNeo - Arcade Games"],
        has_retroachievements: true,
        core_supports_retroachievements: false,
    },
    System {
        folder_name: "arcade_mame_2k3p",
        shared_manuals_folder: Some("arcade"),
        retrokit_manuals_folder: Some("arcade"),
        cart_hash: None,
        rc_hash_kind: None,
        nointro_dats: &[],
        tgdb_platform_ids: &[],
        mister_manual_repos: &[],
        display_name: "Arcade (MAME 2003+)",
        manufacturer: "Various",
        category: SystemCategory::Arcade,
        abbreviation: "2K3P",
        placeholder_color: "#1a1a2e",
        extensions: &["zip"],
        launchbox_platforms: &["Arcade"],
        hidden: false,
        uses_megabit: true,
        // MAME primary, FBNeo fallback — same two-repo lookup as arcade_mame
        // (each libretro-thumbnails repo has box arts the other lacks). MAME
        // 2003+ romsets share names with full MAME, so the FBNeo fallback adds
        // covers MAME's repo is missing.
        thumbnail_repos: &["MAME", "FBNeo - Arcade Games"],
        has_retroachievements: true,
        core_supports_retroachievements: false,
    },
    System {
        folder_name: "arcade_dc",
        shared_manuals_folder: Some("arcade"),
        retrokit_manuals_folder: Some("arcade"),
        cart_hash: None,
        rc_hash_kind: None,
        nointro_dats: &[],
        tgdb_platform_ids: &[],
        mister_manual_repos: &[],
        display_name: "Arcade (Atomiswave/Naomi)",
        manufacturer: "Various",
        category: SystemCategory::Arcade,
        abbreviation: "NAO",
        placeholder_color: "#1a1a2e",
        extensions: &["zip", "chd"],
        launchbox_platforms: &["Sammy Atomiswave", "Sega Naomi", "Sega Naomi 2"],
        hidden: false,
        // GD-ROM / flash-based, not ROM chips.
        uses_megabit: false,
        thumbnail_repos: &["Atomiswave", "Sega - Naomi", "Sega - Naomi 2"],
        has_retroachievements: true,
        core_supports_retroachievements: true,
    },
    System {
        folder_name: "arcade_stv",
        shared_manuals_folder: Some("arcade"),
        retrokit_manuals_folder: Some("arcade"),
        cart_hash: None,
        rc_hash_kind: None,
        nointro_dats: &[],
        tgdb_platform_ids: &[],
        mister_manual_repos: &[],
        display_name: "Sega Titan Video (ST-V)",
        manufacturer: "Sega",
        category: SystemCategory::Arcade,
        abbreviation: "STV",
        placeholder_color: "#1a1a2e",
        extensions: &["zip"],
        // LaunchBox dual-lists most ST-V titles: a sparse `Sega ST-V` entry
        // (often name-only) plus a richer `Arcade` entry that carries the
        // VideoURL, Overview, Wikipedia link, etc. Importing both — combined
        // with the field-level richer-wins merge in `prepare_launchbox_refresh`
        // — fills in the gaps without losing the canonical ST-V tag.
        launchbox_platforms: &["Sega ST-V", "Arcade"],
        hidden: false,
        // Cartridge-based Saturn-derived arcade hardware.
        uses_megabit: true,
        thumbnail_repos: &["MAME"],
        has_retroachievements: true,
        core_supports_retroachievements: false,
    },
    System {
        folder_name: "arcade_triforce",
        shared_manuals_folder: Some("arcade"),
        retrokit_manuals_folder: Some("arcade"),
        cart_hash: None,
        rc_hash_kind: None,
        nointro_dats: &[],
        tgdb_platform_ids: &[],
        mister_manual_repos: &[],
        display_name: "Arcade Triforce",
        manufacturer: "Nintendo / Sega / Namco",
        category: SystemCategory::Arcade,
        abbreviation: "TRI",
        placeholder_color: "#6b5f9f",
        extensions: &[
            "gcm", "iso", "ciso", "gcz", "elf", "dol", "dff", "tgc", "rvz", "m3u", "wia",
        ],
        launchbox_platforms: &["Arcade"],
        hidden: false,
        uses_megabit: false,
        thumbnail_repos: &["MAME"],
        has_retroachievements: false,
        core_supports_retroachievements: false,
    },
    System {
        folder_name: "atari_2600",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("atari2600"),
        cart_hash: None,
        rc_hash_kind: None,
        nointro_dats: &[],
        tgdb_platform_ids: &[22],
        mister_manual_repos: &["manualsdb-atari2600"],
        display_name: "Atari 2600",
        manufacturer: "Atari",
        category: SystemCategory::Console,
        abbreviation: "2600",
        placeholder_color: "#8b4513",
        extensions: &["a26", "bin"],
        launchbox_platforms: &["Atari 2600"],
        hidden: false,
        uses_megabit: true,
        thumbnail_repos: &["Atari - 2600"],
        has_retroachievements: false,
        core_supports_retroachievements: false,
    },
    System {
        folder_name: "atari_5200",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("atari5200"),
        cart_hash: None,
        rc_hash_kind: None,
        nointro_dats: &[],
        tgdb_platform_ids: &[26],
        mister_manual_repos: &["manualsdb-atari5200"],
        display_name: "Atari 5200",
        manufacturer: "Atari",
        category: SystemCategory::Console,
        abbreviation: "5200",
        placeholder_color: "#8b4513",
        extensions: &["a52", "bin"],
        launchbox_platforms: &["Atari 5200"],
        hidden: false,
        uses_megabit: true,
        thumbnail_repos: &["Atari - 5200"],
        has_retroachievements: false,
        core_supports_retroachievements: false,
    },
    System {
        folder_name: "atari_7800",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("atari7800"),
        cart_hash: None,
        rc_hash_kind: None,
        nointro_dats: &[],
        tgdb_platform_ids: &[27],
        mister_manual_repos: &["manualsdb-atari7800"],
        display_name: "Atari 7800",
        manufacturer: "Atari",
        category: SystemCategory::Console,
        abbreviation: "7800",
        placeholder_color: "#8b4513",
        extensions: &["a78", "bin", "cdf"],
        launchbox_platforms: &["Atari 7800"],
        hidden: false,
        uses_megabit: true,
        // Slug renamed upstream from "Atari - 7800 ProSystem"; revisit when
        // catalog-build-time slug resolution lands.
        thumbnail_repos: &["Atari - 7800"],
        has_retroachievements: false,
        core_supports_retroachievements: false,
    },
    System {
        folder_name: "atari_jaguar",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("atarijaguar"),
        cart_hash: None,
        rc_hash_kind: None,
        nointro_dats: &[],
        tgdb_platform_ids: &[28],
        mister_manual_repos: &["manualsdb-jaguar"],
        display_name: "Atari Jaguar",
        manufacturer: "Atari",
        category: SystemCategory::Console,
        abbreviation: "JAG",
        placeholder_color: "#8b4513",
        extensions: &["j64", "jag", "rom", "abs"],
        launchbox_platforms: &["Atari Jaguar"],
        hidden: false,
        uses_megabit: true,
        thumbnail_repos: &["Atari - Jaguar"],
        has_retroachievements: false,
        core_supports_retroachievements: false,
    },
    System {
        folder_name: "atari_jaguarcd",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("atarijaguar"),
        cart_hash: None,
        rc_hash_kind: Some(RcHashKind::JaguarCd),
        nointro_dats: &[],
        tgdb_platform_ids: &[29],
        mister_manual_repos: &["manualsdb-jaguarcd"],
        display_name: "Atari Jaguar CD",
        manufacturer: "Atari",
        category: SystemCategory::Console,
        abbreviation: "JCD",
        placeholder_color: "#8b4513",
        extensions: &["cue", "cdi", "chd"],
        launchbox_platforms: &["Atari Jaguar CD"],
        hidden: false,
        uses_megabit: false,
        // libretro-thumbnails keeps Jaguar CD artwork in the shared Jaguar
        // repository; there is no separate "Atari - Jaguar CD" repository.
        thumbnail_repos: &["Atari - Jaguar"],
        has_retroachievements: true,
        core_supports_retroachievements: true,
    },
    System {
        folder_name: "atari_lynx",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("atarilynx"),
        cart_hash: None,
        rc_hash_kind: None,
        nointro_dats: &[],
        tgdb_platform_ids: &[4924],
        mister_manual_repos: &["manualsdb-atarilynx"],
        display_name: "Atari Lynx",
        manufacturer: "Atari",
        category: SystemCategory::Handheld,
        abbreviation: "LYNX",
        placeholder_color: "#8b4513",
        extensions: &["lnx"],
        launchbox_platforms: &["Atari Lynx"],
        hidden: false,
        uses_megabit: true,
        thumbnail_repos: &["Atari - Lynx"],
        has_retroachievements: false,
        core_supports_retroachievements: false,
    },
    System {
        folder_name: "amstrad_cpc",
        shared_manuals_folder: None,
        retrokit_manuals_folder: None,
        cart_hash: None,
        rc_hash_kind: None,
        nointro_dats: &[],
        tgdb_platform_ids: &[4914],
        mister_manual_repos: &[],
        display_name: "Amstrad CPC",
        manufacturer: "Amstrad",
        category: SystemCategory::Computer,
        abbreviation: "CPC",
        placeholder_color: "#2a4858",
        extensions: &["dsk", "sna", "tap", "cdt", "voc", "cpr", "m3u"],
        launchbox_platforms: &["Amstrad CPC"],
        hidden: false,
        uses_megabit: false,
        thumbnail_repos: &["Amstrad - CPC"],
        has_retroachievements: false,
        core_supports_retroachievements: false,
    },
    System {
        folder_name: "commodore_ami",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("amiga"),
        // Amiga has no No-Intro DAT; identification comes from libretro's
        // WHDLoad (.lha), No-Intro (.ipf), and TOSEC (.adf) DATs, all
        // carrying crc32. These whole-file formats are CRC-hashed (WHDLoad
        // .lha is the RePlayOS default); anything else (.hdf/.m3u) still
        // resolves by filename via `by_stem`.
        cart_hash: Some(CartHashRule {
            extensions: &["lha", "adf", "adz", "dms", "ipf"],
            excluded_name_markers: &[],
        }),
        rc_hash_kind: None,
        nointro_dats: &[],
        tgdb_platform_ids: &[4911],
        mister_manual_repos: &[],
        display_name: "Commodore Amiga",
        manufacturer: "Commodore",
        category: SystemCategory::Computer,
        abbreviation: "AMI",
        placeholder_color: "#4a3728",
        extensions: &[
            "adf", "hdf", "ipf", "lha", "adz", "dms", "fdi", "raw", "hdz", "slave", "info", "uae",
            "m3u",
        ],
        launchbox_platforms: &["Commodore Amiga"],
        hidden: false,
        uses_megabit: false,
        thumbnail_repos: &["Commodore - Amiga"],
        has_retroachievements: false,
        core_supports_retroachievements: false,
    },
    System {
        folder_name: "commodore_amicd",
        shared_manuals_folder: None,
        retrokit_manuals_folder: None,
        cart_hash: None,
        rc_hash_kind: None,
        nointro_dats: &[],
        tgdb_platform_ids: &[4947],
        mister_manual_repos: &[],
        display_name: "Commodore Amiga CD",
        manufacturer: "Commodore",
        category: SystemCategory::Computer,
        abbreviation: "ACD",
        placeholder_color: "#4a3728",
        extensions: &["iso", "cue", "chd", "ccd", "nrg", "mds", "m3u"],
        launchbox_platforms: &["Commodore Amiga CD32"],
        hidden: false,
        uses_megabit: false,
        // commodore_amicd covers CD32 + CDTV hardware
        thumbnail_repos: &["Commodore - CD32", "Commodore - CDTV"],
        has_retroachievements: false,
        core_supports_retroachievements: false,
    },
    System {
        folder_name: "commodore_c64",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("c64"),
        cart_hash: None,
        rc_hash_kind: None,
        nointro_dats: &[],
        tgdb_platform_ids: &[40],
        mister_manual_repos: &[],
        display_name: "Commodore 64",
        manufacturer: "Commodore",
        category: SystemCategory::Computer,
        abbreviation: "C64",
        placeholder_color: "#4a3728",
        extensions: &[
            "d64", "t64", "tap", "prg", "crt", "d71", "d80", "d81", "d82", "g64", "g41", "x64",
            "p00", "bin", "gz", "d6z", "d8z", "g6z", "g4z", "x6z", "cmd", "m3u", "vfl", "vs",
        ],
        launchbox_platforms: &["Commodore 64"],
        hidden: false,
        uses_megabit: false,
        thumbnail_repos: &["Commodore - 64"],
        has_retroachievements: false,
        core_supports_retroachievements: false,
    },
    System {
        folder_name: "ibm_pc",
        shared_manuals_folder: Some("pc"),
        retrokit_manuals_folder: Some("pc"),
        cart_hash: None,
        rc_hash_kind: None,
        nointro_dats: &[],
        tgdb_platform_ids: &[1],
        mister_manual_repos: &[],
        display_name: "IBM PC (DOS)",
        manufacturer: "IBM",
        category: SystemCategory::Computer,
        abbreviation: "DOS",
        placeholder_color: "#2a4858",
        extensions: &[
            "zip", "exe", "com", "bat", "dosz", "iso", "cue", "img", "m3u", "m3u8",
        ],
        launchbox_platforms: &["MS-DOS"],
        hidden: false,
        uses_megabit: false,
        thumbnail_repos: &["DOS"],
        has_retroachievements: false,
        core_supports_retroachievements: false,
    },
    System {
        folder_name: "microsoft_msx",
        shared_manuals_folder: None,
        retrokit_manuals_folder: None,
        cart_hash: Some(CartHashRule {
            extensions: &["rom", "mx1", "mx2"],
            excluded_name_markers: &[],
        }),
        rc_hash_kind: None,
        nointro_dats: &["Microsoft - MSX.dat", "Microsoft - MSX2.dat"],
        tgdb_platform_ids: &[4929],
        mister_manual_repos: &[],
        display_name: "MSX",
        manufacturer: "Microsoft",
        category: SystemCategory::Computer,
        abbreviation: "MSX",
        placeholder_color: "#2a4858",
        extensions: &[
            "rom", "mx1", "mx2", "dsk", "ri", "col", "sg", "sc", "sf", "cas", "m3u",
        ],
        launchbox_platforms: &["Microsoft MSX", "Microsoft MSX2"],
        hidden: false,
        uses_megabit: false,
        thumbnail_repos: &["Microsoft - MSX", "Microsoft - MSX2"],
        has_retroachievements: true,
        core_supports_retroachievements: true,
    },
    System {
        folder_name: "nec_pce",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("pcengine"),
        cart_hash: None,
        rc_hash_kind: None,
        nointro_dats: &[],
        tgdb_platform_ids: &[34],
        mister_manual_repos: &["manualsdb-turbografx16"],
        display_name: "PC Engine / TurboGrafx-16",
        manufacturer: "NEC",
        category: SystemCategory::Console,
        abbreviation: "PCE",
        placeholder_color: "#cc3300",
        extensions: &["pce", "sgx", "toc"],
        launchbox_platforms: &["NEC TurboGrafx-16", "NEC PC Engine"],
        hidden: false,
        // HuCards were credit-card-format cartridges with ROM chips, 2-20 Mbit.
        uses_megabit: true,
        thumbnail_repos: &["NEC - PC Engine - TurboGrafx 16"],
        has_retroachievements: false,
        core_supports_retroachievements: false,
    },
    System {
        folder_name: "nec_pcecd",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("pce-cd"),
        cart_hash: None,
        rc_hash_kind: Some(RcHashKind::PceCd),
        nointro_dats: &[],
        tgdb_platform_ids: &[4955],
        mister_manual_repos: &["manualsdb-turbografxcd"],
        display_name: "PC Engine CD",
        manufacturer: "NEC",
        category: SystemCategory::Console,
        abbreviation: "PCD",
        placeholder_color: "#cc3300",
        extensions: &["cue", "chd", "ccd", "m3u"],
        launchbox_platforms: &["NEC TurboGrafx-CD", "NEC PC Engine CD-ROM"],
        hidden: false,
        uses_megabit: false,
        thumbnail_repos: &["NEC - PC Engine CD - TurboGrafx-CD"],
        has_retroachievements: true,
        core_supports_retroachievements: false,
    },
    System {
        folder_name: "nintendo_ds",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("nds"),
        // DS is deliberately not CRC-identified: ROMs average 64 MB and
        // first-scan hashing would be too slow.
        cart_hash: None,
        rc_hash_kind: None,
        nointro_dats: &[],
        tgdb_platform_ids: &[8],
        mister_manual_repos: &[],
        display_name: "Nintendo DS",
        manufacturer: "Nintendo",
        category: SystemCategory::Handheld,
        abbreviation: "NDS",
        placeholder_color: "#888888",
        extensions: &["nds"],
        launchbox_platforms: &["Nintendo DS"],
        hidden: false,
        // DS era used MB sizing, not Mbit.
        uses_megabit: false,
        thumbnail_repos: &["Nintendo - Nintendo DS"],
        has_retroachievements: false,
        core_supports_retroachievements: false,
    },
    System {
        folder_name: "nintendo_gc",
        shared_manuals_folder: None,
        retrokit_manuals_folder: None,
        cart_hash: None,
        rc_hash_kind: Some(RcHashKind::GameCube),
        nointro_dats: &[],
        tgdb_platform_ids: &[2],
        mister_manual_repos: &[],
        display_name: "Nintendo GameCube",
        manufacturer: "Nintendo",
        category: SystemCategory::Console,
        abbreviation: "GC",
        placeholder_color: "#6355a5",
        extensions: &[
            "gcm", "iso", "ciso", "gcz", "elf", "dol", "dff", "tgc", "rvz", "m3u", "wia",
        ],
        launchbox_platforms: &["Nintendo GameCube"],
        hidden: false,
        uses_megabit: false,
        thumbnail_repos: &["Nintendo - GameCube"],
        has_retroachievements: true,
        core_supports_retroachievements: false,
    },
    System {
        folder_name: "nintendo_wii",
        shared_manuals_folder: None,
        retrokit_manuals_folder: None,
        cart_hash: None,
        rc_hash_kind: Some(RcHashKind::Wii),
        nointro_dats: &[],
        tgdb_platform_ids: &[9],
        mister_manual_repos: &[],
        display_name: "Nintendo Wii",
        manufacturer: "Nintendo",
        category: SystemCategory::Console,
        abbreviation: "WII",
        placeholder_color: "#95b8cf",
        extensions: &[
            "iso", "wbfs", "ciso", "gcz", "elf", "dol", "dff", "wad", "rvz", "m3u", "wia",
        ],
        launchbox_platforms: &["Nintendo Wii"],
        hidden: false,
        uses_megabit: false,
        thumbnail_repos: &["Nintendo - Wii"],
        has_retroachievements: true,
        core_supports_retroachievements: true,
    },
    System {
        folder_name: "nintendo_gb",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("gb"),
        cart_hash: Some(CartHashRule {
            extensions: &["gb", "sgb"],
            excluded_name_markers: &[],
        }),
        rc_hash_kind: None,
        nointro_dats: &["Nintendo - Game Boy.dat"],
        tgdb_platform_ids: &[4],
        mister_manual_repos: &["manualsdb-gameboy"],
        display_name: "Game Boy",
        manufacturer: "Nintendo",
        category: SystemCategory::Handheld,
        abbreviation: "GB",
        placeholder_color: "#8b9c37",
        extensions: &["gb", "sgb"],
        launchbox_platforms: &["Nintendo Game Boy"],
        hidden: false,
        uses_megabit: true,
        thumbnail_repos: &["Nintendo - Game Boy"],
        has_retroachievements: true,
        core_supports_retroachievements: true,
    },
    System {
        folder_name: "nintendo_gba",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("gba"),
        cart_hash: Some(CartHashRule {
            extensions: &["gba"],
            excluded_name_markers: &[],
        }),
        rc_hash_kind: None,
        nointro_dats: &["Nintendo - Game Boy Advance.dat"],
        tgdb_platform_ids: &[5],
        mister_manual_repos: &["manualsdb-gba"],
        display_name: "Game Boy Advance",
        manufacturer: "Nintendo",
        category: SystemCategory::Handheld,
        abbreviation: "GBA",
        placeholder_color: "#4b0082",
        extensions: &["gba"],
        launchbox_platforms: &["Nintendo Game Boy Advance"],
        hidden: false,
        uses_megabit: true,
        thumbnail_repos: &["Nintendo - Game Boy Advance"],
        has_retroachievements: true,
        core_supports_retroachievements: true,
    },
    System {
        folder_name: "nintendo_gbc",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("gbc"),
        cart_hash: Some(CartHashRule {
            extensions: &["gbc", "sgbc"],
            excluded_name_markers: &[],
        }),
        rc_hash_kind: None,
        nointro_dats: &["Nintendo - Game Boy Color.dat"],
        tgdb_platform_ids: &[41],
        mister_manual_repos: &["manualsdb-gbc"],
        display_name: "Game Boy Color",
        manufacturer: "Nintendo",
        category: SystemCategory::Handheld,
        abbreviation: "GBC",
        placeholder_color: "#6a0dad",
        extensions: &["gbc", "sgbc"],
        launchbox_platforms: &["Nintendo Game Boy Color"],
        hidden: false,
        uses_megabit: true,
        thumbnail_repos: &["Nintendo - Game Boy Color"],
        has_retroachievements: true,
        core_supports_retroachievements: true,
    },
    System {
        folder_name: "nintendo_n64",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("n64"),
        cart_hash: Some(CartHashRule {
            extensions: &["z64", "n64", "v64", "bin", "u1"],
            excluded_name_markers: &[],
        }),
        rc_hash_kind: Some(RcHashKind::N64),
        nointro_dats: &["Nintendo - Nintendo 64.dat"],
        tgdb_platform_ids: &[3],
        mister_manual_repos: &["manualsdb-n64"],
        display_name: "Nintendo 64",
        manufacturer: "Nintendo",
        category: SystemCategory::Console,
        abbreviation: "N64",
        placeholder_color: "#009e60",
        extensions: &["z64", "n64", "v64", "bin", "u1"],
        launchbox_platforms: &["Nintendo 64"],
        hidden: false,
        uses_megabit: true,
        thumbnail_repos: &["Nintendo - Nintendo 64"],
        has_retroachievements: true,
        core_supports_retroachievements: true,
    },
    System {
        folder_name: "nintendo_vb",
        shared_manuals_folder: None,
        retrokit_manuals_folder: None,
        cart_hash: Some(CartHashRule {
            extensions: &["vb", "vboy", "bin"],
            excluded_name_markers: &[],
        }),
        rc_hash_kind: Some(RcHashKind::VirtualBoy),
        nointro_dats: &["Nintendo - Virtual Boy.dat"],
        tgdb_platform_ids: &[4918],
        mister_manual_repos: &[],
        display_name: "Virtual Boy",
        manufacturer: "Nintendo",
        category: SystemCategory::Console,
        abbreviation: "VB",
        placeholder_color: "#bb1826",
        extensions: &["vb", "vboy", "bin"],
        launchbox_platforms: &["Nintendo Virtual Boy"],
        hidden: false,
        uses_megabit: true,
        thumbnail_repos: &["Nintendo - Virtual Boy"],
        has_retroachievements: true,
        core_supports_retroachievements: true,
    },
    System {
        folder_name: "nintendo_nes",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("nes"),
        cart_hash: Some(CartHashRule {
            extensions: &["nes", "unif", "unf", "fds"],
            excluded_name_markers: &[],
        }),
        rc_hash_kind: Some(RcHashKind::Nes),
        nointro_dats: &["Nintendo - Nintendo Entertainment System.dat"],
        tgdb_platform_ids: &[7],
        mister_manual_repos: &["manualsdb-fds", "manualsdb-nes"],
        display_name: "NES / Famicom",
        manufacturer: "Nintendo",
        category: SystemCategory::Console,
        abbreviation: "NES",
        placeholder_color: "#c41230",
        extensions: &["nes", "unif", "unf", "fds"],
        launchbox_platforms: &["Nintendo Entertainment System"],
        hidden: false,
        uses_megabit: true,
        thumbnail_repos: &["Nintendo - Nintendo Entertainment System"],
        has_retroachievements: true,
        core_supports_retroachievements: true,
    },
    System {
        folder_name: "nintendo_snes",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("snes"),
        cart_hash: Some(CartHashRule {
            extensions: &["smc", "sfc", "swc", "fig", "bs", "st"],
            excluded_name_markers: &[],
        }),
        rc_hash_kind: Some(RcHashKind::Snes),
        nointro_dats: &["Nintendo - Super Nintendo Entertainment System.dat"],
        tgdb_platform_ids: &[6],
        mister_manual_repos: &["manualsdb-snes"],
        display_name: "Super Nintendo / Super Famicom",
        manufacturer: "Nintendo",
        category: SystemCategory::Console,
        abbreviation: "SNES",
        placeholder_color: "#6b238e",
        extensions: &["smc", "sfc", "swc", "fig", "bs", "st"],
        launchbox_platforms: &["Super Nintendo Entertainment System"],
        hidden: false,
        uses_megabit: true,
        thumbnail_repos: &["Nintendo - Super Nintendo Entertainment System"],
        has_retroachievements: true,
        core_supports_retroachievements: true,
    },
    System {
        folder_name: "panasonic_3do",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("3do"),
        cart_hash: None,
        rc_hash_kind: Some(RcHashKind::ThreeDo),
        nointro_dats: &[],
        tgdb_platform_ids: &[25],
        mister_manual_repos: &["manualsdb-3do"],
        display_name: "3DO",
        manufacturer: "Panasonic",
        category: SystemCategory::Console,
        abbreviation: "3DO",
        placeholder_color: "#2a4858",
        extensions: &["iso", "chd", "cue"],
        launchbox_platforms: &["3DO Interactive Multiplayer"],
        hidden: false,
        uses_megabit: false,
        thumbnail_repos: &["The 3DO Company - 3DO"],
        has_retroachievements: true,
        core_supports_retroachievements: true,
    },
    System {
        folder_name: "philips_cdi",
        shared_manuals_folder: None,
        retrokit_manuals_folder: None,
        cart_hash: None,
        rc_hash_kind: None,
        nointro_dats: &[],
        tgdb_platform_ids: &[4917],
        mister_manual_repos: &["manualsdb-cdi"],
        display_name: "Philips CD-i",
        manufacturer: "Philips",
        category: SystemCategory::Console,
        abbreviation: "CDi",
        placeholder_color: "#2a4858",
        extensions: &["chd", "iso", "cue"],
        launchbox_platforms: &["Philips CD-i"],
        hidden: false,
        uses_megabit: false,
        // Slug renamed upstream from "Philips - CDi"; revisit when
        // catalog-build-time slug resolution lands.
        thumbnail_repos: &["Philips - CD-i"],
        has_retroachievements: false,
        core_supports_retroachievements: false,
    },
    System {
        folder_name: "native_games",
        shared_manuals_folder: Some("pc"),
        retrokit_manuals_folder: Some("pc"),
        cart_hash: None,
        rc_hash_kind: None,
        nointro_dats: &[],
        tgdb_platform_ids: &[],
        mister_manual_repos: &[],
        display_name: "Native Games",
        manufacturer: "RePlayOS",
        category: SystemCategory::Computer,
        abbreviation: "Native",
        placeholder_color: "#2a4858",
        extensions: &[
            "scummvm", "svm", "zsvm", "win", "droid", "unx", "ios", "port", "apk", "yyp", "yyz",
            "gmd", "gmk", "gm6", "gm81", "exe", "anygm", "zgm", "zdkn", "zcoi", "zaitd",
        ],
        launchbox_platforms: &["ScummVM"],
        hidden: false,
        uses_megabit: false,
        thumbnail_repos: &["ScummVM"],
        has_retroachievements: false,
        core_supports_retroachievements: false,
    },
    System {
        folder_name: "scummvm",
        shared_manuals_folder: Some("pc"),
        retrokit_manuals_folder: Some("pc"),
        cart_hash: None,
        rc_hash_kind: None,
        nointro_dats: &[],
        tgdb_platform_ids: &[],
        mister_manual_repos: &[],
        display_name: "ScummVM",
        manufacturer: "Various",
        category: SystemCategory::Computer,
        abbreviation: "SVM",
        placeholder_color: "#2a4858",
        extensions: &["scummvm", "svm", "zsvm"],
        launchbox_platforms: &["ScummVM"],
        hidden: false,
        uses_megabit: false,
        thumbnail_repos: &["ScummVM"],
        has_retroachievements: false,
        core_supports_retroachievements: false,
    },
    System {
        folder_name: "sega_32x",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("sega32x"),
        cart_hash: Some(CartHashRule {
            extensions: &["32x", "bin"],
            excluded_name_markers: &["sega cd 32x", "mega-cd 32x"],
        }),
        rc_hash_kind: None,
        nointro_dats: &["Sega - 32X.dat"],
        tgdb_platform_ids: &[33],
        mister_manual_repos: &["manualsdb-sega32x"],
        display_name: "Sega 32X",
        manufacturer: "Sega",
        category: SystemCategory::Console,
        abbreviation: "32X",
        placeholder_color: "#0060a8",
        extensions: &["32x", "bin", "chd", "cue", "iso", "m3u"],
        launchbox_platforms: &["Sega 32X", "Sega CD 32X"],
        hidden: false,
        uses_megabit: true,
        thumbnail_repos: &["Sega - 32X", "Sega - Mega-CD - Sega CD"],
        has_retroachievements: true,
        core_supports_retroachievements: true,
    },
    System {
        folder_name: "sega_cd",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("segacd"),
        cart_hash: None,
        rc_hash_kind: Some(RcHashKind::SegaCd),
        nointro_dats: &[],
        tgdb_platform_ids: &[21],
        mister_manual_repos: &["manualsdb-segacd"],
        display_name: "Sega CD / Mega-CD",
        manufacturer: "Sega",
        category: SystemCategory::Console,
        abbreviation: "MCD",
        placeholder_color: "#333355",
        extensions: &["chd", "cue", "iso", "m3u"],
        launchbox_platforms: &["Sega CD"],
        hidden: false,
        uses_megabit: false,
        thumbnail_repos: &["Sega - Mega-CD - Sega CD"],
        has_retroachievements: true,
        core_supports_retroachievements: true,
    },
    System {
        folder_name: "sega_dc",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("dreamcast"),
        cart_hash: None,
        rc_hash_kind: Some(RcHashKind::Dreamcast),
        nointro_dats: &[],
        tgdb_platform_ids: &[16],
        mister_manual_repos: &[],
        display_name: "Sega Dreamcast",
        manufacturer: "Sega",
        category: SystemCategory::Console,
        abbreviation: "DC",
        placeholder_color: "#ff6600",
        extensions: &["gdi", "chd", "cdi", "elf", "cue", "lst", "dat", "m3u"],
        launchbox_platforms: &["Sega Dreamcast"],
        hidden: false,
        uses_megabit: false,
        thumbnail_repos: &["Sega - Dreamcast"],
        has_retroachievements: true,
        core_supports_retroachievements: true,
    },
    System {
        folder_name: "sega_gg",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("gamegear"),
        cart_hash: Some(CartHashRule {
            extensions: &["gg"],
            excluded_name_markers: &[],
        }),
        rc_hash_kind: None,
        nointro_dats: &["Sega - Game Gear.dat"],
        tgdb_platform_ids: &[20],
        mister_manual_repos: &["manualsdb-gamegear"],
        display_name: "Sega Game Gear",
        manufacturer: "Sega",
        category: SystemCategory::Handheld,
        abbreviation: "GG",
        placeholder_color: "#1a1a2e",
        extensions: &["gg"],
        launchbox_platforms: &["Sega Game Gear"],
        hidden: false,
        uses_megabit: true,
        thumbnail_repos: &["Sega - Game Gear"],
        has_retroachievements: true,
        core_supports_retroachievements: true,
    },
    System {
        folder_name: "sega_sg",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("sg-1000"),
        cart_hash: Some(CartHashRule {
            extensions: &["sg"],
            excluded_name_markers: &[],
        }),
        rc_hash_kind: None,
        nointro_dats: &["Sega - SG-1000.dat"],
        tgdb_platform_ids: &[4949],
        mister_manual_repos: &["manualsdb-segasg1000"],
        display_name: "Sega SG-1000",
        manufacturer: "Sega",
        category: SystemCategory::Console,
        abbreviation: "SG",
        placeholder_color: "#0060a8",
        extensions: &["sg"],
        launchbox_platforms: &["Sega SG-1000"],
        hidden: false,
        uses_megabit: true,
        thumbnail_repos: &["Sega - SG-1000"],
        has_retroachievements: true,
        core_supports_retroachievements: true,
    },
    System {
        folder_name: "sega_smd",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("megadrive"),
        cart_hash: Some(CartHashRule {
            extensions: &["md", "bin", "gen", "smd"],
            excluded_name_markers: &[],
        }),
        rc_hash_kind: None,
        nointro_dats: &["Sega - Mega Drive - Genesis.dat"],
        tgdb_platform_ids: &[18, 36],
        mister_manual_repos: &["manualsdb-megadrive"],
        display_name: "Sega Mega Drive / Genesis",
        manufacturer: "Sega",
        category: SystemCategory::Console,
        abbreviation: "MD",
        placeholder_color: "#0060a8",
        extensions: &["md", "bin", "gen", "smd"],
        launchbox_platforms: &["Sega Genesis", "Sega Mega Drive"],
        hidden: false,
        uses_megabit: true,
        thumbnail_repos: &["Sega - Mega Drive - Genesis"],
        has_retroachievements: true,
        core_supports_retroachievements: true,
    },
    System {
        folder_name: "sega_sms",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("mastersystem"),
        cart_hash: Some(CartHashRule {
            extensions: &["sms"],
            excluded_name_markers: &[],
        }),
        rc_hash_kind: None,
        nointro_dats: &["Sega - Master System - Mark III.dat"],
        tgdb_platform_ids: &[35],
        mister_manual_repos: &["manualsdb-sms"],
        display_name: "Sega Master System",
        manufacturer: "Sega",
        category: SystemCategory::Console,
        abbreviation: "SMS",
        placeholder_color: "#cc0000",
        extensions: &["sms"],
        launchbox_platforms: &["Sega Master System"],
        hidden: false,
        uses_megabit: true,
        thumbnail_repos: &["Sega - Master System - Mark III"],
        has_retroachievements: true,
        core_supports_retroachievements: true,
    },
    System {
        folder_name: "sega_st",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("saturn"),
        cart_hash: None,
        rc_hash_kind: Some(RcHashKind::SegaCd),
        nointro_dats: &[],
        tgdb_platform_ids: &[17],
        mister_manual_repos: &["manualsdb-segasaturn"],
        display_name: "Sega Saturn",
        manufacturer: "Sega",
        category: SystemCategory::Console,
        abbreviation: "SAT",
        placeholder_color: "#222244",
        extensions: &["chd", "cue", "iso", "ccd", "toc", "m3u"],
        launchbox_platforms: &["Sega Saturn"],
        hidden: false,
        uses_megabit: false,
        thumbnail_repos: &["Sega - Saturn"],
        has_retroachievements: true,
        core_supports_retroachievements: true,
    },
    System {
        folder_name: "sharp_x68k",
        shared_manuals_folder: None,
        retrokit_manuals_folder: None,
        cart_hash: None,
        rc_hash_kind: None,
        nointro_dats: &[],
        tgdb_platform_ids: &[4931],
        mister_manual_repos: &[],
        display_name: "Sharp X68000",
        manufacturer: "Sharp",
        category: SystemCategory::Computer,
        abbreviation: "X68K",
        placeholder_color: "#2a4858",
        extensions: &[
            "dim", "hdf", "m3u", "img", "d88", "88d", "hdm", "dup", "2hd", "xdf", "cmd",
        ],
        launchbox_platforms: &["Sharp X68000"],
        hidden: false,
        uses_megabit: false,
        thumbnail_repos: &["Sharp - X68000"],
        has_retroachievements: false,
        core_supports_retroachievements: false,
    },
    System {
        folder_name: "sinclair_zx",
        shared_manuals_folder: None,
        retrokit_manuals_folder: None,
        cart_hash: None,
        rc_hash_kind: None,
        nointro_dats: &[],
        tgdb_platform_ids: &[4913],
        mister_manual_repos: &[],
        display_name: "ZX Spectrum",
        manufacturer: "Sinclair",
        category: SystemCategory::Computer,
        abbreviation: "ZX",
        placeholder_color: "#2a4858",
        extensions: &[
            "tzx", "tap", "z80", "sna", "rzx", "scl", "trd", "dsk", "dck", "szx",
        ],
        launchbox_platforms: &["Sinclair ZX Spectrum"],
        hidden: false,
        uses_megabit: false,
        thumbnail_repos: &["Sinclair - ZX Spectrum"],
        has_retroachievements: false,
        core_supports_retroachievements: false,
    },
    System {
        folder_name: "snk_ng",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("neogeo"),
        cart_hash: None,
        rc_hash_kind: None,
        nointro_dats: &[],
        tgdb_platform_ids: &[24],
        mister_manual_repos: &["manualsdb-neogeoaes"],
        display_name: "Neo Geo",
        manufacturer: "SNK",
        category: SystemCategory::Arcade,
        abbreviation: "NG",
        placeholder_color: "#b8860b",
        extensions: &["zip"],
        launchbox_platforms: &["SNK Neo Geo AES", "SNK Neo Geo MVS"],
        hidden: false,
        // "330 MEGA" on KOF labels — largest cartridges ever made.
        uses_megabit: true,
        thumbnail_repos: &["SNK - Neo Geo"],
        has_retroachievements: true,
        core_supports_retroachievements: true,
    },
    System {
        folder_name: "snk_ngcd",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("neogeocd"),
        cart_hash: None,
        rc_hash_kind: Some(RcHashKind::NeoGeoCd),
        nointro_dats: &[],
        tgdb_platform_ids: &[4956],
        mister_manual_repos: &["manualsdb-neogeocd"],
        display_name: "Neo Geo CD",
        manufacturer: "SNK",
        category: SystemCategory::Console,
        abbreviation: "NGCD",
        placeholder_color: "#b8860b",
        extensions: &["chd", "cue"],
        launchbox_platforms: &["SNK Neo Geo CD"],
        hidden: false,
        uses_megabit: false,
        thumbnail_repos: &["SNK - Neo Geo CD"],
        has_retroachievements: true,
        core_supports_retroachievements: true,
    },
    System {
        folder_name: "snk_ngp",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("ngp"),
        cart_hash: None,
        rc_hash_kind: None,
        nointro_dats: &[],
        tgdb_platform_ids: &[4922, 4923],
        mister_manual_repos: &["manualsdb-ngp", "manualsdb-ngpc"],
        display_name: "Neo Geo Pocket",
        manufacturer: "SNK",
        category: SystemCategory::Handheld,
        abbreviation: "NGP",
        placeholder_color: "#b8860b",
        extensions: &["ngp", "ngc", "ngpc", "npc"],
        launchbox_platforms: &["SNK Neo Geo Pocket", "SNK Neo Geo Pocket Color"],
        hidden: false,
        uses_megabit: true,
        thumbnail_repos: &["SNK - Neo Geo Pocket"],
        has_retroachievements: false,
        core_supports_retroachievements: false,
    },
    System {
        folder_name: "sony_ps2",
        shared_manuals_folder: None,
        retrokit_manuals_folder: None,
        cart_hash: None,
        rc_hash_kind: Some(RcHashKind::Ps2),
        nointro_dats: &[],
        tgdb_platform_ids: &[11],
        mister_manual_repos: &[],
        display_name: "PlayStation 2",
        manufacturer: "Sony",
        category: SystemCategory::Console,
        abbreviation: "PS2",
        placeholder_color: "#003791",
        extensions: &[
            "elf", "iso", "ciso", "cue", "gz", "chd", "cso", "zso", "m3u",
        ],
        launchbox_platforms: &["Sony Playstation 2"],
        hidden: false,
        uses_megabit: false,
        thumbnail_repos: &["Sony - PlayStation 2"],
        has_retroachievements: true,
        core_supports_retroachievements: false,
    },
    System {
        folder_name: "sony_psp",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("psp"),
        cart_hash: None,
        rc_hash_kind: Some(RcHashKind::Psp),
        nointro_dats: &[],
        tgdb_platform_ids: &[13],
        mister_manual_repos: &[],
        display_name: "PlayStation Portable",
        manufacturer: "Sony",
        category: SystemCategory::Handheld,
        abbreviation: "PSP",
        placeholder_color: "#2d2d2d",
        // Keep this list aligned with RePlayOS's PPSSPP core configuration.
        // PSP is only playable on Pi 5; RePlayOS does not support ZIP archives
        // for this system.
        extensions: &["elf", "iso", "cso", "prx", "pbp", "chd"],
        launchbox_platforms: &["Sony PSP"],
        hidden: false,
        uses_megabit: false,
        thumbnail_repos: &["Sony - PlayStation Portable"],
        has_retroachievements: true,
        // PPSSPP is on RA's supported-core list; confirm against the
        // device's /opt/replay/cores/cores.cfg once a build ships PSP.
        core_supports_retroachievements: true,
    },
    System {
        folder_name: "sony_psx",
        shared_manuals_folder: None,
        retrokit_manuals_folder: Some("psx"),
        cart_hash: None,
        rc_hash_kind: Some(RcHashKind::Psx),
        nointro_dats: &[],
        tgdb_platform_ids: &[10],
        mister_manual_repos: &["manualsdb-psx"],
        display_name: "PlayStation",
        manufacturer: "Sony",
        category: SystemCategory::Console,
        abbreviation: "PS1",
        placeholder_color: "#003791",
        extensions: &[
            "chd", "cue", "bin", "img", "pbp", "m3u", "exe", "psexe", "iso", "ecm", "mds", "psf",
        ],
        launchbox_platforms: &["Sony Playstation"],
        hidden: false,
        uses_megabit: false,
        thumbnail_repos: &["Sony - PlayStation"],
        has_retroachievements: true,
        core_supports_retroachievements: false,
    },
    System {
        folder_name: "alpha_player",
        shared_manuals_folder: None,
        retrokit_manuals_folder: None,
        cart_hash: None,
        rc_hash_kind: None,
        nointro_dats: &[],
        tgdb_platform_ids: &[],
        mister_manual_repos: &[],
        display_name: "Alpha Player",
        manufacturer: "RePlayOS",
        category: SystemCategory::Utility,
        abbreviation: "VID",
        placeholder_color: "#333333",
        extensions: &[
            "mkv", "avi", "mp4", "mp3", "flac", "ogg", "f4v", "f4f", "3gp", "ogm", "flv", "m4a",
            "webm", "3g2", "mov", "wmv", "mpg", "mpeg", "vob", "asf", "divx", "m2p", "m2ts", "ps",
            "ts", "mxf", "wma", "wav", "s3m", "it", "xm", "mod", "ay", "gbs", "gym", "hes", "kss",
            "nsf", "nsfe", "sap", "spc", "vgm", "vgz",
        ],
        launchbox_platforms: &[],
        // Hidden until a dedicated media section exists — Alpha Player's "ROMs"
        // are video files (mkv, avi, mp4, …), not games, so the game-centric UI
        // (metadata, box art, "games" labels) doesn't fit.
        hidden: true,
        uses_megabit: false,
        thumbnail_repos: &[],
        has_retroachievements: false,
        core_supports_retroachievements: false,
    },
];

impl System {
    /// Local manuals folder under `<storage>/manuals/` — the shared pooled
    /// folder when set, otherwise the system's own folder name.
    pub fn manuals_folder(&self) -> &'static str {
        self.shared_manuals_folder.unwrap_or(self.folder_name)
    }

    /// Whether this system should be excluded from UI-facing lists.
    pub fn is_hidden(&self) -> bool {
        self.hidden
    }

    /// Whether this system is arcade-class according to the system registry.
    pub fn is_arcade(&self) -> bool {
        self.category == SystemCategory::Arcade
    }

    /// Whether this system's ROM sizes should be displayed in Megabit (Mbit/Kbit)
    /// rather than the default KB/MB/GB.
    pub fn uses_megabit(&self) -> bool {
        self.uses_megabit
    }

    /// GameFAQs title-search URL for `title`, or `None` for utility systems
    /// (e.g. Alpha Player) whose "ROMs" aren't games.
    ///
    /// GameFAQs has no system-scoped search URL that accepts string slugs
    /// (the `platform=` param requires numeric IDs), so this is a global
    /// title-only search.
    pub fn gamefaqs_search_url(&self, title: &str) -> Option<String> {
        if self.category == SystemCategory::Utility {
            return None;
        }
        let encoded: String = url::form_urlencoded::byte_serialize(title.as_bytes()).collect();
        Some(format!(
            "https://gamefaqs.gamespot.com/search?game={encoded}"
        ))
    }
}

/// Check whether a system (by folder name) should display ROM sizes in Megabit.
///
/// Convenience function for use from the app crate when only a folder name
/// string is available (e.g., from `RomEntry.game.system`).
pub fn find_system_uses_megabit(folder_name: &str) -> bool {
    find_system(folder_name).is_some_and(|s| s.uses_megabit)
}

/// All systems that should be shown in the UI (excludes hidden ones).
pub fn visible_systems() -> impl Iterator<Item = &'static System> {
    SYSTEMS.iter().filter(|s| !s.is_hidden())
}

/// Build a map from LaunchBox platform names to system folder names.
/// Derived from the `launchbox_platforms` field on each `System`.
pub fn launchbox_platform_map() -> std::collections::HashMap<&'static str, Vec<&'static str>> {
    let mut m: std::collections::HashMap<&'static str, Vec<&'static str>> =
        std::collections::HashMap::new();
    for sys in SYSTEMS {
        for &platform in sys.launchbox_platforms {
            m.entry(platform).or_default().push(sys.folder_name);
        }
    }
    m
}

/// Deterministic CRC32 fingerprint of the current LaunchBox platform map.
///
/// Bumps whenever a system is added/removed or its `launchbox_platforms` field
/// changes — gates the LaunchBox auto-import so a fresh deploy that added a
/// new system (e.g. `arcade_stv`) triggers a re-parse even when the upstream
/// XML hash is unchanged.
pub fn launchbox_platform_map_fingerprint() -> String {
    let mut entries: Vec<(&'static str, Vec<&'static str>)> = SYSTEMS
        .iter()
        .filter(|s| !s.launchbox_platforms.is_empty())
        .map(|s| {
            let mut platforms: Vec<&'static str> = s.launchbox_platforms.to_vec();
            platforms.sort_unstable();
            (s.folder_name, platforms)
        })
        .collect();
    // Sort folders and each system's platform tags so the fingerprint is
    // insensitive to *cosmetic* reordering of SYSTEMS (or of a system's
    // launchbox_platforms slice): reordering doesn't change the map's meaning,
    // so it must not trigger a spurious full LaunchBox re-import. The sort is
    // deliberately load-bearing for that stability, not for correctness of any
    // single fingerprint (SYSTEMS already has a fixed declaration order).
    entries.sort_unstable_by_key(|(folder, _)| *folder);
    let mut hasher = crc32fast::Hasher::new();
    for (folder, platforms) in &entries {
        hasher.update(folder.as_bytes());
        hasher.update(b"\0");
        for p in platforms {
            hasher.update(p.as_bytes());
            hasher.update(b"\x01");
        }
        hasher.update(b"\n");
    }
    format!("{:08x}", hasher.finalize())
}

/// Look up a system by its folder name.
pub fn find_system(folder_name: &str) -> Option<&'static System> {
    SYSTEMS.iter().find(|s| s.folder_name == folder_name)
}

/// Local manuals folder name for a system id (`<storage>/manuals/<folder>/`).
/// Unknown systems fall back to the id itself.
pub fn manual_folder_name(system: &str) -> &str {
    match find_system(system) {
        Some(sys) => sys.manuals_folder(),
        None => system,
    }
}

/// Local manuals folders to scan for a system: the current layout folder
/// first, then the legacy retrokit-named folder when it differs. The legacy
/// dir normally disappears via the startup migration, but files it leaves
/// behind (merge conflicts, mid-move failures, skipped symlinks) must stay
/// visible until it is gone.
pub fn manual_scan_folders(system: &str) -> Vec<&str> {
    let primary = manual_folder_name(system);
    let mut folders = vec![primary];
    if let Some(legacy) = find_system(system).and_then(|sys| sys.retrokit_manuals_folder)
        && legacy != primary
    {
        folders.push(legacy);
    }
    folders
}

/// Resolve a system folder name to its user-facing display name.
/// Falls back to the folder name when unknown.
pub fn system_display_name(folder_name: &str) -> String {
    find_system(folder_name)
        .map(|s| s.display_name.to_string())
        .unwrap_or_else(|| folder_name.to_string())
}

/// Short abbreviation for compact display (e.g. "SNES", "MD", "ZX"), or the
/// folder name when the system is unknown. Mirrors [`system_display_name`].
pub fn system_abbreviation(folder_name: &str) -> String {
    find_system(folder_name)
        .map(|s| s.abbreviation.to_string())
        .unwrap_or_else(|| folder_name.to_string())
}

/// libretro-thumbnails repo names for a system folder, or `None` when the
/// system is unknown or has no configured repos. Convenience over
/// `find_system(name).map(|s| s.thumbnail_repos).filter(|r| !r.is_empty())`
/// for callers that only have a `&str` folder name.
pub fn system_thumbnail_repos(folder_name: &str) -> Option<&'static [&'static str]> {
    find_system(folder_name)
        .map(|s| s.thumbnail_repos)
        .filter(|r| !r.is_empty())
}

/// Check whether a system folder name refers to an arcade system.
/// Uses the system registry rather than hardcoded folder name lists.
pub fn is_arcade_system(folder_name: &str) -> bool {
    find_system(folder_name).is_some_and(System::is_arcade)
}

/// Whether `folder_name` is a non-game multimedia system whose entries are not
/// indexed in the game library — today only Alpha Player (RePlayOS' video and
/// audio player). The device writes the same Recents/Favorites play markers for
/// these as for games, so a detail-page lookup that misses the library must
/// render a minimal multimedia view instead of treating the miss as "ROM not found".
pub fn is_multimedia_system(folder_name: &str) -> bool {
    find_system(folder_name).is_some_and(|s| matches!(s.category, SystemCategory::Utility))
}

/// Whether the library resolves RetroAchievements for `folder_name` (see
/// [`System::has_retroachievements`]). Unknown systems return `false`.
pub fn system_has_retroachievements(folder_name: &str) -> bool {
    find_system(folder_name).is_some_and(|s| s.has_retroachievements)
}

/// Whether RePlayOS's core for `folder_name` supports RetroAchievements at all
/// (see [`System::core_supports_retroachievements`]). Unknown systems return
/// `false`. This does not account for the device's `.chd` hash-generation bug,
/// which is a per-file concern handled at the game-detail view.
pub fn system_core_supports_retroachievements(folder_name: &str) -> bool {
    find_system(folder_name).is_some_and(|s| s.core_supports_retroachievements)
}

/// Which upstream curates a given arcade ROM's metadata.
///
/// Each upstream (FBNeo DAT, MAME 2003+ XML, MAME current XML, Flycast CSV)
/// has its own row per ROM in `arcade_game`. The runtime merges these by
/// per-system priority — see [`arcade_source_priority`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(usize)]
pub enum ArcadeSource {
    Fbneo = 0,
    Mame = 1,
    Mame2k3p = 2,
    Naomi = 3,
}

impl ArcadeSource {
    /// All variants, in deterministic order. Used as the runtime fallback
    /// after a system's priority list is exhausted.
    pub const ALL: [ArcadeSource; 4] = [
        ArcadeSource::Mame,
        ArcadeSource::Mame2k3p,
        ArcadeSource::Fbneo,
        ArcadeSource::Naomi,
    ];

    /// String tag stored in `arcade_game.source` and `arcade_release_date.source`.
    pub const fn as_str(self) -> &'static str {
        match self {
            ArcadeSource::Fbneo => "fbneo",
            ArcadeSource::Mame => "mame",
            ArcadeSource::Mame2k3p => "mame_2k3p",
            ArcadeSource::Naomi => "naomi",
        }
    }

    /// Inverse of `as_str`. Returns `None` for unknown tags.
    pub fn from_tag(tag: &str) -> Option<Self> {
        match tag {
            "fbneo" => Some(ArcadeSource::Fbneo),
            "mame" => Some(ArcadeSource::Mame),
            "mame_2k3p" => Some(ArcadeSource::Mame2k3p),
            "naomi" => Some(ArcadeSource::Naomi),
            _ => None,
        }
    }

    /// 0-based index, matching the position in [`ArcadeSource::ALL`] when used
    /// to index into a fixed-size `[Option<T>; 4]` keyed by source.
    pub const fn idx(self) -> usize {
        self as usize
    }
}

/// Ordered upstream priority for an arcade system. Highest-priority first;
/// later entries are field-by-field fallbacks during merge.
///
/// Mirrors the per-system fallback shape used by the `thumbnail_repos` field
/// on [`System`].
///
/// Returns an empty slice for non-arcade systems.
pub fn arcade_source_priority(folder_name: &str) -> &'static [ArcadeSource] {
    use ArcadeSource::*;
    match folder_name {
        "arcade_fbneo" => &[Fbneo, Mame, Mame2k3p],
        "arcade_mame" => &[Mame, Mame2k3p, Fbneo],
        "arcade_mame_2k3p" => &[Mame2k3p, Mame, Fbneo],
        "arcade_dc" => &[Naomi, Mame, Mame2k3p, Fbneo],
        "arcade_stv" => &[Mame, Mame2k3p, Fbneo],
        "arcade_triforce" => &[Mame, Mame2k3p, Fbneo],
        "snk_ng" => &[Mame, Mame2k3p, Fbneo],
        _ => &[],
    }
}

/// Extract the system folder name from a favorite/recent filename.
/// E.g., "sega_smd@Sonic.md.fav" → "sega_smd"
pub fn system_from_fav_filename(filename: &str) -> Option<&str> {
    let (system, rest) = filename.split_once('@')?;
    if system.is_empty() || rest.is_empty() {
        return None;
    }
    Some(system)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_known_system() {
        let sys = find_system("nintendo_nes").unwrap();
        assert_eq!(sys.display_name, "NES / Famicom");
        assert_eq!(sys.category, SystemCategory::Console);
    }

    #[test]
    fn find_unknown_system() {
        assert!(find_system("unknown_system").is_none());
    }

    #[test]
    fn manuals_folder_defaults_to_folder_name() {
        assert_eq!(manual_folder_name("nintendo_snes"), "nintendo_snes");
        assert_eq!(manual_folder_name("sega_smd"), "sega_smd");
        // Unknown systems fall back to the id itself.
        assert_eq!(manual_folder_name("unknown_system"), "unknown_system");
    }

    #[test]
    fn manuals_folder_pools_arcade_and_pc() {
        assert_eq!(manual_folder_name("arcade_mame"), "arcade");
        assert_eq!(manual_folder_name("arcade_stv"), "arcade");
        assert_eq!(manual_folder_name("ibm_pc"), "pc");
        assert_eq!(manual_folder_name("scummvm"), "pc");
    }

    #[test]
    fn manual_scan_folders_include_surviving_legacy_dir() {
        // Renamed systems scan the legacy retrokit-named folder too, so
        // migration leftovers stay visible.
        assert_eq!(
            manual_scan_folders("nintendo_snes"),
            vec!["nintendo_snes", "snes"]
        );
        // Pooled folders never moved; nothing legacy to scan.
        assert_eq!(manual_scan_folders("arcade_mame"), vec!["arcade"]);
        assert_eq!(manual_scan_folders("scummvm"), vec!["pc"]);
        // No retrokit source, no legacy dir.
        assert_eq!(manual_scan_folders("sharp_x68k"), vec!["sharp_x68k"]);
        assert_eq!(
            manual_scan_folders("unknown_system"),
            vec!["unknown_system"]
        );
    }

    #[test]
    fn mister_manual_repo_keys_are_unique() {
        // A repo key appearing under two systems would ingest its CSV twice.
        let mut seen = std::collections::HashSet::new();
        for sys in SYSTEMS {
            for repo in sys.mister_manual_repos {
                assert!(repo.starts_with("manualsdb-"), "{repo}");
                assert!(seen.insert(repo), "duplicate MiSTer repo key {repo}");
            }
        }
        assert_eq!(seen.len(), 29);
    }

    #[test]
    fn catalog_source_fields_spot_checks() {
        let sys = |id: &str| find_system(id).unwrap();
        assert_eq!(
            sys("nintendo_snes").nointro_dats,
            &["Nintendo - Super Nintendo Entertainment System.dat"]
        );
        assert_eq!(sys("sega_smd").tgdb_platform_ids, &[18, 36]);
        assert_eq!(
            sys("snk_ngp").mister_manual_repos,
            &["manualsdb-ngp", "manualsdb-ngpc"]
        );
        // Arcade and utility systems have no per-system catalog sources.
        for id in ["arcade_mame", "scummvm", "alpha_player"] {
            assert!(sys(id).nointro_dats.is_empty());
            assert!(sys(id).tgdb_platform_ids.is_empty());
            assert!(sys(id).mister_manual_repos.is_empty());
            assert!(sys(id).cart_hash.is_none());
            assert!(sys(id).rc_hash_kind.is_none());
        }
    }

    #[test]
    fn rc_hash_kinds_split_carts_and_discs() {
        use super::RcHashKind::*;
        let kind = |id: &str| find_system(id).unwrap().rc_hash_kind;
        assert_eq!(kind("nintendo_snes"), Some(Snes));
        assert!(kind("nintendo_snes").unwrap().is_cart());
        // Saturn shares the Sega CD recipe.
        assert_eq!(kind("sega_st"), Some(SegaCd));
        assert!(kind("sega_dc").unwrap().is_disc());
        assert_eq!(kind("atari_jaguarcd"), Some(JaguarCd));
        // Whole-file carts have no runtime recipe (RA hash = No-Intro md5).
        assert_eq!(kind("nintendo_gba"), None);
    }

    #[test]
    fn retrokit_manuals_keys_are_source_specific() {
        let key = |id: &str| find_system(id).unwrap().retrokit_manuals_folder;
        assert_eq!(key("nintendo_snes"), Some("snes"));
        assert_eq!(key("sega_smd"), Some("megadrive"));
        assert_eq!(key("scummvm"), Some("pc"));
        assert_eq!(key("arcade_stv"), Some("arcade"));
        // No retrokit manuals for these systems.
        assert_eq!(key("sharp_x68k"), None);
    }

    #[test]
    fn arcade_classification_comes_from_system_registry() {
        assert!(find_system("arcade_fbneo").unwrap().is_arcade());
        assert!(is_arcade_system("arcade_dc"));
        assert!(is_arcade_system("arcade_stv"));
        assert!(!is_arcade_system("nintendo_snes"));
        assert!(!is_arcade_system("unknown_arcade_like_name"));
    }

    #[test]
    fn alpha_player_is_a_multimedia_system() {
        // Alpha Player movies/audio aren't games, so the detail page renders a
        // minimal multimedia view instead of erroring with "ROM not found".
        assert!(is_multimedia_system("alpha_player"));
        assert!(!is_multimedia_system("nintendo_snes"));
        assert!(!is_multimedia_system("arcade_fbneo"));
        assert!(!is_multimedia_system("unknown_system"));
    }

    #[test]
    fn parse_system_from_fav() {
        assert_eq!(
            system_from_fav_filename("sega_smd@Sonic.md.fav"),
            Some("sega_smd")
        );
        assert_eq!(
            system_from_fav_filename("arcade_fbneo@ffight.zip.fav"),
            Some("arcade_fbneo")
        );
    }

    #[test]
    fn system_from_fav_rejects_malformed() {
        assert_eq!(system_from_fav_filename("no_at_sign.fav"), None);
        assert_eq!(system_from_fav_filename("@missing_system.fav"), None);
        assert_eq!(system_from_fav_filename("system@"), None);
        assert_eq!(system_from_fav_filename(""), None);
    }

    #[test]
    fn uses_megabit_cartridge_systems() {
        // Nintendo cartridge systems
        assert!(find_system("nintendo_nes").unwrap().uses_megabit());
        assert!(find_system("nintendo_snes").unwrap().uses_megabit());
        assert!(find_system("nintendo_n64").unwrap().uses_megabit());
        assert!(find_system("nintendo_gb").unwrap().uses_megabit());
        assert!(find_system("nintendo_gbc").unwrap().uses_megabit());
        assert!(find_system("nintendo_gba").unwrap().uses_megabit());
        // Sega cartridge systems
        assert!(find_system("sega_smd").unwrap().uses_megabit());
        assert!(find_system("sega_sms").unwrap().uses_megabit());
        assert!(find_system("sega_sg").unwrap().uses_megabit());
        assert!(find_system("sega_gg").unwrap().uses_megabit());
        assert!(find_system("sega_32x").unwrap().uses_megabit());
        // Atari cartridge systems
        assert!(find_system("atari_2600").unwrap().uses_megabit());
        assert!(find_system("atari_5200").unwrap().uses_megabit());
        assert!(find_system("atari_7800").unwrap().uses_megabit());
        assert!(find_system("atari_jaguar").unwrap().uses_megabit());
        assert!(find_system("atari_lynx").unwrap().uses_megabit());
        // NEC / SNK cartridge
        assert!(find_system("nec_pce").unwrap().uses_megabit());
        assert!(find_system("snk_ng").unwrap().uses_megabit());
        assert!(find_system("snk_ngp").unwrap().uses_megabit());
        // Arcade ROM-chip boards
        assert!(find_system("arcade_fbneo").unwrap().uses_megabit());
        assert!(find_system("arcade_mame").unwrap().uses_megabit());
        assert!(find_system("arcade_mame_2k3p").unwrap().uses_megabit());
        // STV: cartridge-based Saturn arcade hardware
        assert!(find_system("arcade_stv").unwrap().uses_megabit());
    }

    #[test]
    fn uses_megabit_non_megabit_systems() {
        // DS uses MB, not Mbit
        assert!(!find_system("nintendo_ds").unwrap().uses_megabit());
        // arcade_dc is disc/flash-based
        assert!(!find_system("arcade_dc").unwrap().uses_megabit());
        // Disc-based systems
        assert!(!find_system("sony_psx").unwrap().uses_megabit());
        assert!(!find_system("sega_dc").unwrap().uses_megabit());
        assert!(!find_system("sega_cd").unwrap().uses_megabit());
        assert!(!find_system("sega_st").unwrap().uses_megabit());
        assert!(!find_system("atari_jaguarcd").unwrap().uses_megabit());
        assert!(!find_system("nec_pcecd").unwrap().uses_megabit());
        assert!(!find_system("snk_ngcd").unwrap().uses_megabit());
        // Computer / floppy-based
        assert!(!find_system("commodore_ami").unwrap().uses_megabit());
        assert!(!find_system("commodore_c64").unwrap().uses_megabit());
        assert!(!find_system("ibm_pc").unwrap().uses_megabit());
        assert!(!find_system("microsoft_msx").unwrap().uses_megabit());
        assert!(!find_system("sinclair_zx").unwrap().uses_megabit());
    }

    #[test]
    fn find_system_uses_megabit_known() {
        assert!(find_system_uses_megabit("nintendo_snes"));
        assert!(find_system_uses_megabit("sega_smd"));
        assert!(find_system_uses_megabit("arcade_fbneo"));
        assert!(find_system_uses_megabit("arcade_stv"));
    }

    #[test]
    fn find_system_uses_megabit_non_megabit() {
        assert!(!find_system_uses_megabit("sony_psx"));
        assert!(!find_system_uses_megabit("nintendo_ds"));
        assert!(!find_system_uses_megabit("arcade_dc"));
        assert!(!find_system_uses_megabit("microsoft_msx"));
    }

    #[test]
    fn find_system_uses_megabit_unknown() {
        assert!(!find_system_uses_megabit("totally_unknown"));
        assert!(!find_system_uses_megabit(""));
    }

    #[test]
    fn alpha_player_is_only_hidden_system() {
        let hidden: Vec<&str> = SYSTEMS
            .iter()
            .filter(|s| s.is_hidden())
            .map(|s| s.folder_name)
            .collect();
        assert_eq!(hidden, vec!["alpha_player"]);
    }

    #[test]
    fn arcade_stv_is_registered() {
        let stv = find_system("arcade_stv").expect("arcade_stv must be in SYSTEMS");
        assert_eq!(stv.display_name, "Sega Titan Video (ST-V)");
        assert_eq!(stv.manufacturer, "Sega");
        assert_eq!(stv.category, SystemCategory::Arcade);
        assert_eq!(stv.abbreviation, "STV");
        assert_eq!(stv.extensions, &["zip"]);
        assert!(stv.uses_megabit);
        assert!(!stv.hidden);
        assert_eq!(stv.thumbnail_repos, &["MAME"]);
    }

    #[test]
    fn psp_is_registered_with_replayos_formats() {
        let psp = find_system("sony_psp").expect("sony_psp must be in SYSTEMS");
        assert_eq!(psp.display_name, "PlayStation Portable");
        assert_eq!(psp.category, SystemCategory::Handheld);
        assert_eq!(psp.extensions, &["elf", "iso", "cso", "prx", "pbp", "chd"]);
        assert_eq!(psp.launchbox_platforms, &["Sony PSP"]);
        assert_eq!(psp.thumbnail_repos, &["Sony - PlayStation Portable"]);
        assert!(psp.has_retroachievements);
        assert!(psp.core_supports_retroachievements);
    }

    #[test]
    fn jaguar_cd_is_registered_as_a_disc_system() {
        let jaguar = find_system("atari_jaguar").expect("atari_jaguar must be in SYSTEMS");
        let jaguar_cd = find_system("atari_jaguarcd").expect("atari_jaguarcd must be in SYSTEMS");
        assert_eq!(jaguar_cd.display_name, "Atari Jaguar CD");
        assert_eq!(jaguar_cd.category, SystemCategory::Console);
        assert_eq!(jaguar_cd.extensions, &["cue", "cdi", "chd"]);
        assert_eq!(jaguar_cd.tgdb_platform_ids, &[29]);
        assert_eq!(jaguar_cd.launchbox_platforms, &["Atari Jaguar CD"]);
        assert_eq!(jaguar_cd.thumbnail_repos, &["Atari - Jaguar"]);
        assert_eq!(jaguar_cd.thumbnail_repos, jaguar.thumbnail_repos);
        assert!(!jaguar_cd.uses_megabit);

        assert_eq!(jaguar.mister_manual_repos, &["manualsdb-jaguar"]);
        assert_eq!(jaguar_cd.mister_manual_repos, &["manualsdb-jaguarcd"]);
    }

    #[test]
    fn gamecube_and_ps2_use_replayos_system_names_and_formats() {
        for (folder, extensions, platform, repo, tgdb_id) in [
            (
                "nintendo_gc",
                &[
                    "gcm", "iso", "ciso", "gcz", "elf", "dol", "dff", "tgc", "rvz", "m3u", "wia",
                ][..],
                "Nintendo GameCube",
                "Nintendo - GameCube",
                2,
            ),
            (
                "sony_ps2",
                &[
                    "elf", "iso", "ciso", "cue", "gz", "chd", "cso", "zso", "m3u",
                ][..],
                "Sony Playstation 2",
                "Sony - PlayStation 2",
                11,
            ),
        ] {
            let system = find_system(folder).unwrap();
            assert_eq!(system.extensions, extensions);
            assert_eq!(system.category, SystemCategory::Console);
            assert_eq!(system.launchbox_platforms, &[platform]);
            assert_eq!(system.thumbnail_repos, &[repo]);
            assert_eq!(system.tgdb_platform_ids, &[tgdb_id]);
            assert!(!system.hidden);
            assert!(!system.uses_megabit);
            assert!(system.rc_hash_kind.is_some_and(RcHashKind::is_disc));
            assert!(system.has_retroachievements);
        }
    }

    #[test]
    fn replayos_2_0_52_systems_are_registered() {
        for (folder, extensions, platform, thumbnail_repo) in [
            (
                "nintendo_wii",
                &[
                    "iso", "wbfs", "ciso", "gcz", "elf", "dol", "dff", "wad", "rvz", "m3u", "wia",
                ][..],
                "Nintendo Wii",
                "Nintendo - Wii",
            ),
            (
                "arcade_triforce",
                &[
                    "gcm", "iso", "ciso", "gcz", "elf", "dol", "dff", "tgc", "rvz", "m3u", "wia",
                ][..],
                "Arcade",
                "MAME",
            ),
            (
                "nintendo_vb",
                &["vb", "vboy", "bin"][..],
                "Nintendo Virtual Boy",
                "Nintendo - Virtual Boy",
            ),
        ] {
            let system = find_system(folder).unwrap();
            assert_eq!(system.extensions, extensions);
            assert!(system.launchbox_platforms.contains(&platform));
            assert!(system.thumbnail_repos.contains(&thumbnail_repo));
        }
        let wii = find_system("nintendo_wii").unwrap();
        assert_eq!(wii.rc_hash_kind, Some(RcHashKind::Wii));
        assert!(wii.has_retroachievements);
        assert!(wii.core_supports_retroachievements);

        let virtual_boy = find_system("nintendo_vb").unwrap();
        assert_eq!(virtual_boy.rc_hash_kind, Some(RcHashKind::VirtualBoy));
        assert_eq!(virtual_boy.nointro_dats, &["Nintendo - Virtual Boy.dat"]);
        assert!(virtual_boy.has_retroachievements);
        assert!(virtual_boy.core_supports_retroachievements);

        // RA has no published Triforce game sets yet. Do not claim an arcade
        // game is matched through the unrelated FBNeo/MAME arcade catalog.
        let triforce = find_system("arcade_triforce").unwrap();
        assert!(!triforce.has_retroachievements);
    }

    #[test]
    fn arcade_stv_metadata_source_priority() {
        let priority = arcade_source_priority("arcade_stv");
        assert_eq!(
            priority,
            &[
                ArcadeSource::Mame,
                ArcadeSource::Mame2k3p,
                ArcadeSource::Fbneo
            ]
        );
    }

    #[test]
    fn every_arcade_system_has_explicit_source_priority() {
        // `arcade_source_priority` is a match keyed by folder name, parallel to
        // the `thumbnail_repos` field. Adding an Arcade system without a match
        // arm silently falls back to `ArcadeSource::ALL` order instead of an
        // intentional per-system priority. Catch that here so a new arcade
        // system must choose its source order explicitly (mirrors the
        // `thumbnail_repos_set_for_non_utility_systems` guard).
        for sys in SYSTEMS {
            if sys.category != SystemCategory::Arcade {
                continue;
            }
            assert!(
                !arcade_source_priority(sys.folder_name).is_empty(),
                "Arcade system '{}' has no arcade_source_priority arm. \
                 Add one in arcade_source_priority() so its metadata merge \
                 uses an intentional source order, not the ALL fallback.",
                sys.folder_name
            );
        }
    }

    #[test]
    fn launchbox_platform_map_covers_non_utility_systems() {
        // Every non-utility, non-hidden system should have at least one
        // LaunchBox platform mapping. This catches forgotten mappings when
        // adding new systems.
        let exceptions: [&str; 0] = []; // All non-utility systems should have LaunchBox mappings
        for sys in SYSTEMS {
            if sys.category == SystemCategory::Utility || exceptions.contains(&sys.folder_name) {
                continue;
            }
            assert!(
                !sys.launchbox_platforms.is_empty(),
                "System '{}' has no LaunchBox platform mapping. \
                 Add launchbox_platforms to its definition in systems.rs.",
                sys.folder_name
            );
        }
    }

    #[test]
    fn thumbnail_repos_set_for_non_utility_systems() {
        // Mirrors the LaunchBox-coverage test: every non-utility, non-hidden
        // system should have at least one libretro-thumbnails repo, so new
        // systems don't silently miss out on box-art enrichment.
        for sys in SYSTEMS {
            if sys.category == SystemCategory::Utility || sys.hidden {
                continue;
            }
            assert!(
                !sys.thumbnail_repos.is_empty(),
                "System '{}' has no thumbnail_repos. \
                 Set thumbnail_repos to the libretro-thumbnails repo name(s) \
                 in its definition in systems.rs.",
                sys.folder_name
            );
        }
    }

    #[test]
    fn gamefaqs_search_url_encodes_title_and_skips_utility() {
        let snes = find_system("nintendo_snes").unwrap();
        let url = snes.gamefaqs_search_url("Super Mario World").unwrap();
        assert_eq!(
            url,
            "https://gamefaqs.gamespot.com/search?game=Super+Mario+World"
        );
        // ScummVM (Computer) → link shown; global title search finds the
        // game on its original platform (DOS/Amiga/...).
        assert!(
            find_system("scummvm")
                .unwrap()
                .gamefaqs_search_url("Day of the Tentacle")
                .is_some()
        );
        // Alpha Player (Utility) → no link; "ROMs" are video files.
        assert!(
            find_system("alpha_player")
                .unwrap()
                .gamefaqs_search_url("anything")
                .is_none()
        );
    }

    #[test]
    fn launchbox_platform_map_values_are_valid_systems() {
        let map = launchbox_platform_map();
        for (platform, folders) in &map {
            for folder in folders {
                assert!(
                    find_system(folder).is_some(),
                    "LaunchBox platform '{}' maps to unknown system folder '{}'",
                    platform,
                    folder
                );
            }
        }
    }
}
