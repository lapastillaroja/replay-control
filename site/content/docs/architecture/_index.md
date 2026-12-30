---
title: "Architecture"
description: "Replay Control architecture and implementation details."
weight: 100
toc: true
layout: single
---

Replay Control is a Leptos 0.8 SSR web application for managing retro game libraries on RePlayOS. The Cargo workspace groups the app, two libraries and two build tools under `crates/`. The libretro TV core uses a separate workspace.

---

## Documents

- [Technical Foundation](technical-foundation.md) — Crates, stack, embedded databases, ROM identification, cross-compilation, key file paths
- [Design Decisions](design-decisions.md) — Performance decisions, memory budget, rejected alternatives
- [Startup Pipeline](startup-pipeline.md) — Background initialization phases
- [Library Build Pipeline](library-build-pipeline.md) — Scan/rescan/rebuild design, deferred identity, temporary-table reconcile
- [Database Schema](database-schema.md) — SQLite tables, indexes, and migrations
- [Server Functions](server-functions.md) — Leptos SSR, resource patterns, response caching
- [Connection Pooling](connection-pooling.md) — deadpool setup and exFAT safety
- [Enrichment](enrichment.md) — Box art, genre, rating population pipeline
- [Arcade Boards](arcade-boards.md) — Board attribution from MAME/FBNeo sourcefiles, the fused spelling table, the board-merge priority
- [ROM Classification](rom-classification.md) — Filename parsing and tier assignment
- [Activity System](activity-system.md) — Mutual exclusion and progress broadcasting
