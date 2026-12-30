#[cfg(target_os = "windows")]
mod windows_tests {
    use std::fs::{self, OpenOptions};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tempfile::TempDir;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};
    use yafa_core::{
        CacheDb, CollisionPolicy, FontFormat, YafaPaths, YafaState, reconcile_startup,
    };
    use yafa_os::{
        ActivationTarget, OsFontManager, Removal, SystemFontOrigin, WindowsFontManager,
        is_font_family_loaded_in_gdi, process_pending_cleanup, sync_active_fonts,
    };

    static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

    struct TestRegistryGuard {
        root_subkey: String,
        fonts_subkey: String,
    }

    impl TestRegistryGuard {
        fn new() -> Self {
            let n = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
            let root_subkey = format!(r"SOFTWARE\yafa-test-{}-{n}", std::process::id());
            let fonts_subkey = format!(r"{root_subkey}\Fonts");
            Self {
                root_subkey,
                fonts_subkey,
            }
        }
    }

    impl Drop for TestRegistryGuard {
        fn drop(&mut self) {
            let wide: Vec<u16> = std::ffi::OsStr::new(&self.root_subkey)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            unsafe {
                RegDeleteTreeW(HKEY_CURRENT_USER, wide.as_ptr());
            }
        }
    }

    #[test]
    fn a_system_font_is_removed_completely_or_not_at_all() {
        let reg = TestRegistryGuard::new();
        let tmp = TempDir::new().unwrap();
        let fonts = tmp.path().join("Fonts");
        let family = format!("Yafa Removal Test {}", std::process::id());
        let manager = WindowsFontManager::with_config(fonts.join("yafa"), &reg.fonts_subkey);

        // Activated by another manager, whose folder is the font folder of the user here.
        let source = tmp.path().join("Source.ttf");
        fs::write(&source, build_valid_gdi_ttf(&family)).unwrap();
        let installer =
            WindowsFontManager::with_config(tmp.path().to_path_buf(), &reg.fonts_subkey);
        let target = ActivationTarget {
            family_slug: "Fonts".into(),
            filename: "Test.ttf".into(),
            source_path: source.clone(),
            display_name: None,
            format: FontFormat::Ttf,
        };
        let installed = installer.activate_fonts(&[target]).unwrap();
        assert_eq!(installed.activated.len(), 1, "{:?}", installed.failed);
        let font = fonts.join("Test.ttf");
        let is_registered = || installer.list_active_managed().unwrap()[0].is_registered;

        // Neither the fonts of Yafa, nor those of other font managers, nor those for all users.
        for other in [
            fonts.join(r"yafa\inter\Inter.ttf"),
            fonts.join(r"other\Inter.ttf"),
            source,
        ] {
            assert_eq!(manager.removal_of(&other), Removal::Never);
            let removed = manager.remove_system_font(&other, &mut |_| panic!("not its business"));
            assert!(removed.is_err());
        }

        assert_eq!(manager.removal_of(&font), Removal::Allowed);
        let refused = manager.remove_system_font(&font, &mut |_| {
            assert!(!is_registered());
            Err(yafa_os::OsError::Config("in use".into()))
        });
        assert!(refused.is_err());
        assert!(is_registered());
        assert!(is_font_family_loaded_in_gdi(&family));

        let bin = tmp.path().join("bin.ttf");
        manager
            .remove_system_font(&font, &mut |path| {
                fs::rename(path, &bin).unwrap();
                Ok(())
            })
            .unwrap();
        assert!(!is_font_family_loaded_in_gdi(&family));
        // With the file back in place, only the registry entry is missing.
        fs::rename(&bin, &font).unwrap();
        assert!(!is_registered());
    }

    /// Builds a complete, Windows GDI-valid TrueType font (`.ttf`) with `.notdef` and `'A'`.
    fn build_valid_gdi_ttf(family: &str) -> Vec<u8> {
        let head = build_head_table();
        let hhea = build_hhea_table();
        let maxp = build_maxp_table();
        let os2 = build_os2_table();
        let hmtx = build_hmtx_table();
        let cmap = build_cmap_table();
        let (glyf, loca) = build_glyf_and_loca_tables();
        let name = build_name_table(family, "Regular");
        let post = build_post_table();

        let mut tables: Vec<([u8; 4], Vec<u8>)> = vec![
            (*b"OS/2", os2),
            (*b"cmap", cmap),
            (*b"glyf", glyf),
            (*b"head", head),
            (*b"hhea", hhea),
            (*b"hmtx", hmtx),
            (*b"loca", loca),
            (*b"maxp", maxp),
            (*b"name", name),
            (*b"post", post),
        ];
        tables.sort_by_key(|(tag, _)| *tag);

        let num_tables = tables.len() as u16;
        let max_pow2 = 1u16 << (15 - num_tables.leading_zeros());
        let search_range = max_pow2 * 16;
        let entry_selector = max_pow2.trailing_zeros() as u16;
        let range_shift = num_tables * 16 - search_range;

        let header_len = 12 + 16 * tables.len();
        let mut out = Vec::new();
        out.extend_from_slice(&[0x00, 0x01, 0x00, 0x00]); // sfntVersion
        push_u16(&mut out, num_tables);
        push_u16(&mut out, search_range);
        push_u16(&mut out, entry_selector);
        push_u16(&mut out, range_shift);

        let mut offset = header_len as u32;
        let mut head_offset = 0usize;
        let mut payloads = Vec::new();

        for (tag, data) in &tables {
            if tag == b"head" {
                head_offset = offset as usize;
            }
            let checksum = table_checksum(data);
            out.extend_from_slice(tag);
            push_u32(&mut out, checksum);
            push_u32(&mut out, offset);
            push_u32(&mut out, data.len() as u32);

            let padded_len = (data.len() + 3) & !3;
            payloads.push((data, padded_len));
            offset += padded_len as u32;
        }

        for (data, padded_len) in payloads {
            out.extend_from_slice(data);
            out.resize(out.len() + (padded_len - data.len()), 0);
        }

        // Write `head.checkSumAdjustment` = 0xB1B0AFBA - total file checksum.
        let total = table_checksum(&out);
        let adj = 0xB1B0_AFBAu32.wrapping_sub(total);
        out[head_offset + 8..head_offset + 12].copy_from_slice(&adj.to_be_bytes());
        out
    }

    fn build_head_table() -> Vec<u8> {
        let mut buf = vec![0u8; 54];
        write_u16(&mut buf, 0, 1); // majorVersion
        write_u16(&mut buf, 2, 0); // minorVersion
        write_u32(&mut buf, 4, 0x0001_0000); // fontRevision 1.0
        write_u32(&mut buf, 12, 0x5F0F_3CF5); // magicNumber
        write_u16(&mut buf, 16, 0x000B); // flags
        write_u16(&mut buf, 18, 1000); // unitsPerEm
        // Non-zero created/modified timestamps (seconds since 1904-01-01).
        buf[20..28].copy_from_slice(&3_800_000_000i64.to_be_bytes());
        buf[28..36].copy_from_slice(&3_800_000_000i64.to_be_bytes());
        write_i16(&mut buf, 36, 50); // xMin
        write_i16(&mut buf, 38, 0); // yMin
        write_i16(&mut buf, 40, 450); // xMax
        write_i16(&mut buf, 42, 700); // yMax
        write_u16(&mut buf, 46, 8); // lowestRecPPEM
        write_i16(&mut buf, 48, 2); // fontDirectionHint
        write_i16(&mut buf, 50, 0); // indexToLocFormat (short)
        buf
    }

    fn build_hhea_table() -> Vec<u8> {
        let mut buf = vec![0u8; 36];
        write_u16(&mut buf, 0, 1); // majorVersion
        write_u16(&mut buf, 2, 0); // minorVersion
        write_i16(&mut buf, 4, 700); // ascender
        write_i16(&mut buf, 6, -200); // descender
        write_i16(&mut buf, 8, 0); // lineGap
        write_u16(&mut buf, 10, 600); // advanceWidthMax
        write_i16(&mut buf, 12, 0); // minLeftSideBearing
        write_i16(&mut buf, 14, 150); // minRightSideBearing
        write_i16(&mut buf, 16, 450); // xMaxExtent
        write_i16(&mut buf, 18, 1); // caretSlopeRise
        write_u16(&mut buf, 34, 3); // numberOfHMetrics
        buf
    }

    fn build_maxp_table() -> Vec<u8> {
        let mut buf = vec![0u8; 32];
        write_u32(&mut buf, 0, 0x0001_0000); // version 1.0
        write_u16(&mut buf, 4, 3); // numGlyphs (.notdef, space, 'A')
        write_u16(&mut buf, 6, 4); // maxPoints
        write_u16(&mut buf, 8, 1); // maxContours
        write_u16(&mut buf, 16, 2); // maxZones
        buf
    }

    fn build_os2_table() -> Vec<u8> {
        let mut buf = vec![0u8; 96];
        write_u16(&mut buf, 0, 3); // version 3 (widely accepted by Win GDI)
        write_i16(&mut buf, 2, 550); // xAvgCharWidth
        write_u16(&mut buf, 4, 400); // usWeightClass
        write_u16(&mut buf, 6, 5); // usWidthClass
        write_u16(&mut buf, 16, 650); // ySubscriptXSize
        write_u16(&mut buf, 18, 600); // ySubscriptYSize
        write_u16(&mut buf, 20, 0); // ySubscriptXOffset
        write_u16(&mut buf, 22, 140); // ySubscriptYOffset
        write_u16(&mut buf, 24, 650); // ySuperscriptXSize
        write_u16(&mut buf, 26, 600); // ySuperscriptYSize
        write_u16(&mut buf, 28, 0); // ySuperscriptXOffset
        write_u16(&mut buf, 30, 480); // ySuperscriptYOffset
        write_u16(&mut buf, 32, 50); // yStrikeoutSize
        write_u16(&mut buf, 34, 250); // yStrikeoutPosition
        write_u32(&mut buf, 42, 1); // ulUnicodeRange1 (Basic Latin)
        buf[58..62].copy_from_slice(b"YAFA"); // achVendID
        write_u16(&mut buf, 62, 0x0040); // fsSelection = REGULAR
        write_u16(&mut buf, 64, 0x0020); // usFirstCharIndex = ' '
        write_u16(&mut buf, 66, 0x0041); // usLastCharIndex = 'A'
        write_i16(&mut buf, 68, 700); // sTypoAscender
        write_i16(&mut buf, 70, -200); // sTypoDescender
        write_i16(&mut buf, 72, 0); // sTypoLineGap
        write_u16(&mut buf, 74, 700); // usWinAscent
        write_u16(&mut buf, 76, 200); // usWinDescent
        write_u32(&mut buf, 78, 1); // ulCodePageRange1 (Latin 1)
        write_i16(&mut buf, 86, 500); // sxHeight
        write_i16(&mut buf, 88, 700); // sCapHeight
        write_u16(&mut buf, 90, 0); // usDefaultChar
        write_u16(&mut buf, 92, 0x0020); // usBreakChar
        write_u16(&mut buf, 94, 1); // usMaxContext
        buf
    }

    fn build_hmtx_table() -> Vec<u8> {
        let mut buf = Vec::with_capacity(12);
        push_u16(&mut buf, 500); // .notdef advanceWidth
        push_i16(&mut buf, 50); // .notdef lsb
        push_u16(&mut buf, 300); // space advanceWidth
        push_i16(&mut buf, 0); // space lsb
        push_u16(&mut buf, 600); // 'A' advanceWidth
        push_i16(&mut buf, 50); // 'A' lsb
        buf
    }

    fn build_cmap_table() -> Vec<u8> {
        // Format 4 subtable: 0x0020 -> glyph 1, 0x0041 -> glyph 2, sentinel 0xFFFF -> 0.
        let mut sub = Vec::new();
        push_u16(&mut sub, 4); // format
        push_u16(&mut sub, 40); // length (14 + 3*8 + 2)
        push_u16(&mut sub, 0); // language
        push_u16(&mut sub, 6); // segCountX2 (3 segments)
        push_u16(&mut sub, 4); // searchRange
        push_u16(&mut sub, 1); // entrySelector
        push_u16(&mut sub, 2); // rangeShift
        push_u16(&mut sub, 0x0020); // endCode[0]
        push_u16(&mut sub, 0x0041); // endCode[1]
        push_u16(&mut sub, 0xFFFF); // endCode[2]
        push_u16(&mut sub, 0); // reservedPad
        push_u16(&mut sub, 0x0020); // startCode[0]
        push_u16(&mut sub, 0x0041); // startCode[1]
        push_u16(&mut sub, 0xFFFF); // startCode[2]
        push_i16(&mut sub, 1 - 0x0020i16); // idDelta[0]
        push_i16(&mut sub, 2 - 0x0041i16); // idDelta[1]
        push_i16(&mut sub, 1); // idDelta[2]
        push_u16(&mut sub, 0); // idRangeOffset[0]
        push_u16(&mut sub, 0); // idRangeOffset[1]
        push_u16(&mut sub, 0); // idRangeOffset[2]

        let mut cmap = Vec::new();
        push_u16(&mut cmap, 0); // version
        push_u16(&mut cmap, 1); // numTables
        push_u16(&mut cmap, 3); // platformID = Windows
        push_u16(&mut cmap, 1); // encodingID = Unicode BMP
        push_u32(&mut cmap, 12); // subtableOffset
        cmap.extend_from_slice(&sub);
        cmap
    }

    fn build_rect_glyph() -> Vec<u8> {
        let mut g = Vec::new();
        push_i16(&mut g, 1); // numberOfContours
        push_i16(&mut g, 50); // xMin
        push_i16(&mut g, 0); // yMin
        push_i16(&mut g, 450); // xMax
        push_i16(&mut g, 700); // yMax
        push_u16(&mut g, 3); // endPtsOfContours[0]
        push_u16(&mut g, 0); // instructionLength
        g.extend_from_slice(&[0x01, 0x01, 0x01, 0x01]);
        // x deltas (i16): 50, 450, 450, 50
        push_i16(&mut g, 50);
        push_i16(&mut g, 400);
        push_i16(&mut g, 0);
        push_i16(&mut g, -400);
        // y deltas (i16): 0, 0, 700, 700
        push_i16(&mut g, 0);
        push_i16(&mut g, 0);
        push_i16(&mut g, 700);
        push_i16(&mut g, 0);
        if !g.len().is_multiple_of(2) {
            g.push(0);
        }
        g
    }

    fn build_glyf_and_loca_tables() -> (Vec<u8>, Vec<u8>) {
        let rect = build_rect_glyph();
        let mut glyf = Vec::new();
        let mut loca = Vec::with_capacity(8);

        // glyph 0 (.notdef): rectangle
        push_u16(&mut loca, 0);
        glyf.extend_from_slice(&rect);
        // glyph 1 (space): empty
        push_u16(&mut loca, (glyf.len() / 2) as u16);
        // glyph 2 ('A'): rectangle
        push_u16(&mut loca, (glyf.len() / 2) as u16);
        glyf.extend_from_slice(&rect);
        push_u16(&mut loca, (glyf.len() / 2) as u16);

        (glyf, loca)
    }

    fn build_name_table(family: &str, subfamily: &str) -> Vec<u8> {
        let full = format!("{family} {subfamily}");
        let ps = family.replace(' ', "");
        let unique = format!("1.000;YAFA;{ps}");
        let entries = [
            (0u16, "Copyright (c) yafa test suite"),
            (1u16, family),
            (2u16, subfamily),
            (3u16, unique.as_str()),
            (4u16, full.as_str()),
            (5u16, "Version 1.000"),
            (6u16, ps.as_str()),
        ];

        let mut string_data = Vec::new();
        let mut records = Vec::new();
        for (id, text) in entries {
            let off = string_data.len() as u16;
            for unit in text.encode_utf16() {
                push_u16(&mut string_data, unit);
            }
            let len = string_data.len() as u16 - off;
            push_u16(&mut records, 3);
            push_u16(&mut records, 1);
            push_u16(&mut records, 0x0409);
            push_u16(&mut records, id);
            push_u16(&mut records, len);
            push_u16(&mut records, off);
        }

        let mut name = Vec::new();
        push_u16(&mut name, 0);
        push_u16(&mut name, entries.len() as u16);
        push_u16(&mut name, 6 + records.len() as u16);
        name.extend_from_slice(&records);
        name.extend_from_slice(&string_data);
        name
    }

    fn build_post_table() -> Vec<u8> {
        let mut buf = vec![0u8; 32];
        write_u32(&mut buf, 0, 0x0003_0000); // format 3.0
        buf
    }

    fn table_checksum(data: &[u8]) -> u32 {
        let mut sum = 0u32;
        for chunk in data.chunks(4) {
            let mut word = [0u8; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            sum = sum.wrapping_add(u32::from_be_bytes(word));
        }
        sum
    }

    fn push_u16(buf: &mut Vec<u8>, v: u16) {
        buf.extend_from_slice(&v.to_be_bytes());
    }

    fn push_i16(buf: &mut Vec<u8>, v: i16) {
        buf.extend_from_slice(&v.to_be_bytes());
    }

    fn push_u32(buf: &mut Vec<u8>, v: u32) {
        buf.extend_from_slice(&v.to_be_bytes());
    }

    fn write_u16(buf: &mut [u8], off: usize, v: u16) {
        buf[off..off + 2].copy_from_slice(&v.to_be_bytes());
    }

    fn write_i16(buf: &mut [u8], off: usize, v: i16) {
        buf[off..off + 2].copy_from_slice(&v.to_be_bytes());
    }

    fn write_u32(buf: &mut [u8], off: usize, v: u32) {
        buf[off..off + 4].copy_from_slice(&v.to_be_bytes());
    }

    #[test]
    fn windows_activate_deactivate_gdi_visibility_and_unlocked_library() {
        let tmp = TempDir::new().unwrap();
        let reg_guard = TestRegistryGuard::new();
        let family_name = format!("YafaTestVis{}", std::process::id());
        let font_bytes = build_valid_gdi_ttf(&family_name);

        let src_dir = tmp.path().join("library").join("yafa-test-vis");
        fs::create_dir_all(&src_dir).unwrap();
        let src_path = src_dir.join("YafaTestVis-Regular.ttf");
        fs::write(&src_path, &font_bytes).unwrap();

        let active_dir = tmp.path().join("os-fonts").join("yafa");
        let manager = WindowsFontManager::with_config(active_dir.clone(), &reg_guard.fonts_subkey);

        let target = ActivationTarget {
            family_slug: "yafa-test-vis".to_string(),
            filename: "YafaTestVis-Regular.ttf".to_string(),
            source_path: src_path.clone(),
            display_name: Some(family_name.clone()),
            format: FontFormat::Ttf,
        };

        let act = manager.activate_fonts(&[target]).expect("activate font");
        assert_eq!(act.activated.len(), 1);
        assert!(act.activated[0].is_file());
        assert!(is_font_family_loaded_in_gdi(&family_name));

        // Original file in library/ must remain completely unlocked while active.
        let mut handle = OpenOptions::new()
            .write(true)
            .open(&src_path)
            .expect("library font must stay unlocked while active");
        use std::io::Write;
        handle.flush().unwrap();
        drop(handle);

        let managed = manager.list_active_managed().unwrap();
        assert_eq!(managed.len(), 1);

        let deact = manager
            .deactivate_fonts(&[(
                "yafa-test-vis".to_string(),
                "YafaTestVis-Regular.ttf".to_string(),
            )])
            .expect("deactivate font");
        assert_eq!(deact.deactivated.len(), 1);
        assert!(deact.pending_cleanup.is_empty());
        assert!(!is_font_family_loaded_in_gdi(&family_name));
        assert!(manager.list_active_managed().unwrap().is_empty());
    }

    #[test]
    fn windows_locked_active_copy_records_and_clears_pending_cleanup() {
        let tmp = TempDir::new().unwrap();
        let reg_guard = TestRegistryGuard::new();
        let family_name = format!("YafaTestLock{}", std::process::id());
        let font_bytes = build_valid_gdi_ttf(&family_name);

        let paths = YafaPaths::from_roots(tmp.path().join("YafaFonts"), tmp.path().join("cache"));
        paths.ensure_dirs().unwrap();
        fs::write(paths.inbox.join("YafaTestLock.ttf"), &font_bytes).unwrap();

        let mut db = CacheDb::open(&paths.cache_db).unwrap();
        let mut state = YafaState::default();
        reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::Prompt).unwrap();

        let slug = format!("yafatestlock{}", std::process::id());
        state.set_family_active(&slug, true);

        let active_dir = tmp.path().join("os-fonts").join("yafa");
        let manager = WindowsFontManager::with_config(active_dir.clone(), &reg_guard.fonts_subkey);

        let sync1 = sync_active_fonts(&manager, &paths, &db, &state).expect("sync activate");
        assert_eq!(sync1.activated, 1);

        let active_copy = active_dir.join(&slug).join("YafaTestLock.ttf");
        assert!(active_copy.is_file());

        // Simulate an open design app locking the active copy (FILE_SHARE_READ only, no delete).
        let lock_handle = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&active_copy)
            .expect("open lock handle");

        state.set_family_active(&slug, false);
        let sync2 = sync_active_fonts(&manager, &paths, &db, &state).expect("sync deactivate");
        assert_eq!(sync2.pending_cleanup_recorded, 1);
        assert_eq!(db.list_pending_cleanup().unwrap().len(), 1);

        // Re-activating while the file is still locked in pending_cleanup should cancel cleanup
        // and re-register the font cleanly with Windows GDI.
        state.set_family_active(&slug, true);
        let sync_reactivate =
            sync_active_fonts(&manager, &paths, &db, &state).expect("sync reactivate");
        assert_eq!(sync_reactivate.activated, 1);
        assert!(db.list_pending_cleanup().unwrap().is_empty());
        assert!(is_font_family_loaded_in_gdi(&family_name));

        // Deactivate again while still locked so we can verify pending_cleanup deletes after unlock.
        state.set_family_active(&slug, false);
        let sync3 = sync_active_fonts(&manager, &paths, &db, &state).expect("sync deactivate 2");
        assert_eq!(sync3.pending_cleanup_recorded, 1);
        assert_eq!(db.list_pending_cleanup().unwrap().len(), 1);

        // Once the app closes and releases the lock, pending_cleanup deletes the copy cleanly.
        drop(lock_handle);
        let cleared = process_pending_cleanup(&db).expect("process pending cleanup");
        assert_eq!(cleared, 1);
        assert!(!active_copy.exists());
        assert!(db.list_pending_cleanup().unwrap().is_empty());
    }

    #[test]
    fn windows_updates_changed_files_and_isolates_rejected_ones() {
        let tmp = TempDir::new().unwrap();
        let reg_guard = TestRegistryGuard::new();
        let old_family = format!("YafaTestOld{}", std::process::id());
        let new_family = format!("YafaTestNew{}", std::process::id());

        let paths = YafaPaths::from_roots(tmp.path().join("YafaFonts"), tmp.path().join("cache"));
        paths.ensure_dirs().unwrap();
        let library_file = paths.family_dir("upd").join("Upd.ttf");
        fs::create_dir_all(library_file.parent().unwrap()).unwrap();
        fs::write(&library_file, build_valid_gdi_ttf(&old_family)).unwrap();

        let mut db = CacheDb::open(&paths.cache_db).unwrap();
        let mut state = YafaState::default();
        state.set_family_active("upd", true);
        reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::Prompt).unwrap();

        let active_dir = tmp.path().join("os-fonts").join("yafa");
        let manager = WindowsFontManager::with_config(active_dir.clone(), &reg_guard.fonts_subkey);
        assert_eq!(
            sync_active_fonts(&manager, &paths, &db, &state)
                .unwrap()
                .activated,
            1
        );
        assert!(is_font_family_loaded_in_gdi(&old_family));

        // New version while an app holds the old copy: the old font keeps working.
        let new_bytes = build_valid_gdi_ttf(&new_family);
        fs::write(&library_file, &new_bytes).unwrap();
        reconcile_startup(&paths, &mut db, &mut state, CollisionPolicy::Prompt).unwrap();
        let active_copy = active_dir.join("upd").join("Upd.ttf");
        let lock = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&active_copy)
            .unwrap();
        let blocked = sync_active_fonts(&manager, &paths, &db, &state).unwrap();
        assert_eq!((blocked.updated, blocked.failures.len()), (0, 1));
        assert!(db.list_pending_cleanup().unwrap().is_empty());
        assert!(is_font_family_loaded_in_gdi(&old_family));
        drop(lock);

        // Once released, the next sync brings in the new version.
        let done = sync_active_fonts(&manager, &paths, &db, &state).unwrap();
        assert_eq!((done.updated, done.failures.len()), (1, 0));
        assert!(fs::read(&active_copy).unwrap() == new_bytes);
        assert!(is_font_family_loaded_in_gdi(&new_family));
        assert!(!is_font_family_loaded_in_gdi(&old_family));

        // Windows rejects one file; the other one is still activated and nothing is left over.
        let bad = tmp.path().join("bad.ttf");
        fs::write(&bad, b"not a font").unwrap();
        let good_family = format!("YafaTestGood{}", std::process::id());
        let good = tmp.path().join("good.ttf");
        fs::write(&good, build_valid_gdi_ttf(&good_family)).unwrap();
        let target = |name: &str, source: &std::path::Path| ActivationTarget {
            family_slug: "mix".into(),
            filename: name.into(),
            source_path: source.to_path_buf(),
            display_name: Some(format!("Yafa Mix {name}")),
            format: FontFormat::Ttf,
        };
        let report = manager
            .activate_fonts(&[target("bad.ttf", &bad), target("good.ttf", &good)])
            .unwrap();
        assert_eq!((report.activated.len(), report.failed.len()), (1, 1));
        assert!(!active_dir.join("mix").join("bad.ttf").exists());
        assert!(is_font_family_loaded_in_gdi(&good_family));

        let all = [("upd", "Upd.ttf"), ("mix", "good.ttf")].map(|(a, b)| (a.into(), b.into()));
        manager.deactivate_fonts(&all).unwrap();
        assert!(!is_font_family_loaded_in_gdi(&good_family));
    }

    #[test]
    fn windows_discover_system_fonts_excludes_yafa_dir_and_classifies_origins() {
        let tmp = TempDir::new().unwrap();
        let reg_guard = TestRegistryGuard::new();
        let active_dir = tmp.path().join("os-fonts").join("yafa");
        let manager = WindowsFontManager::with_config(active_dir.clone(), &reg_guard.fonts_subkey);

        let fonts = manager.discover_system_fonts().expect("discover fonts");
        assert!(
            !fonts.is_empty(),
            "expected at least one Windows system font"
        );
        assert!(fonts.iter().all(|f| !f.path.starts_with(&active_dir)));

        // Every Windows install has OS-bundled fonts (e.g. Arial / Segoe UI) owned by TrustedInstaller.
        let os_bundled: Vec<_> = fonts
            .iter()
            .filter(|f| f.origin == SystemFontOrigin::OsBundled)
            .collect();
        assert!(
            !os_bundled.is_empty(),
            "expected OS-bundled Windows fonts classified as OsBundled"
        );
        assert!(
            os_bundled.iter().all(|f| f
                .path
                .to_string_lossy()
                .to_ascii_lowercase()
                .contains("\\fonts\\")),
            "OS-bundled fonts must reside in Windows Fonts directory"
        );
    }
}

#[cfg(target_os = "linux")]
mod linux_tests {
    use std::fs;

    use tempfile::TempDir;
    use yafa_core::FontFormat;
    use yafa_os::{ActivationTarget, LinuxFontManager, OsFontManager};

    #[test]
    fn linux_symlink_activation_and_deactivation() {
        let tmp = TempDir::new().unwrap();
        let src = tmp.path().join("Test.ttf");
        fs::write(&src, b"dummy").unwrap();

        let active_dir = tmp.path().join("xdg").join("fonts").join("yafa");
        let manager = LinuxFontManager::with_fonts_dir(active_dir.clone());

        let act = manager
            .activate_fonts(&[ActivationTarget {
                family_slug: "test".to_string(),
                filename: "Test.ttf".to_string(),
                source_path: src,
                display_name: Some("Test".to_string()),
                format: FontFormat::Ttf,
            }])
            .unwrap();
        assert_eq!(act.activated.len(), 1);
        assert!(
            active_dir
                .join("test")
                .join("Test.ttf")
                .symlink_metadata()
                .is_ok()
        );

        let deact = manager
            .deactivate_fonts(&[("test".to_string(), "Test.ttf".to_string())])
            .unwrap();
        assert_eq!(deact.deactivated.len(), 1);
        assert!(manager.list_active_managed().unwrap().is_empty());
    }
}
