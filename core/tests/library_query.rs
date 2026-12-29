mod support;

use sample_library_core::{Core, LibraryQuery, LibraryRow, SoundType, TagSource};
use support::{LibraryFixture, WavFormat};
use tempfile::TempDir;

fn scanned(library: &LibraryFixture) -> (TempDir, Core) {
    let data_dir = tempfile::tempdir().unwrap();
    let core = Core::open(data_dir.path()).unwrap();
    core.set_library_root(library.root()).unwrap();
    core.rescan().unwrap();
    (data_dir, core)
}

fn all() -> LibraryQuery {
    LibraryQuery {
        limit: 1000,
        ..LibraryQuery::default()
    }
}

fn query(core: &Core, query: LibraryQuery) -> Vec<LibraryRow> {
    core.query_library(&query).unwrap().rows
}

fn ids(rows: &[LibraryRow]) -> Vec<&str> {
    rows.iter().map(|r| r.id.as_str()).collect()
}

/// Auto Tag names of a row.
fn auto_tags(row: &LibraryRow) -> Vec<&str> {
    row.tags
        .iter()
        .filter(|t| t.source == TagSource::Auto)
        .map(|t| t.name.as_str())
        .collect()
}

#[test]
fn every_sample_has_a_pack_auto_tag() {
    let library = LibraryFixture::typical();
    let (_data, core) = scanned(&library);

    let rows = query(&core, all());
    assert_eq!(rows.len(), core.list_samples().unwrap().len());
    for row in &rows {
        assert!(
            auto_tags(row).contains(&row.pack.as_str()),
            "{} lacks its Pack Auto Tag: {:?}",
            row.id,
            row.tags
        );
    }
    let lead = rows
        .iter()
        .find(|r| r.id == "Vendor/SID From Mars/WAV/Leads/Lead 01.wav")
        .unwrap();
    assert!(auto_tags(lead).contains(&"SID From Mars"));
}

/// The Sound Type of each of `paths`, after scanning a
/// Library holding exactly those files.
fn sound_types_of(paths: &[&str]) -> Vec<(String, SoundType)> {
    let library = paths.iter().fold(LibraryFixture::empty(), |lib, path| {
        lib.wav(path, WavFormat::MONO_16)
    });
    let (_data, core) = scanned(&library);
    let mut found: Vec<(String, SoundType)> = paths
        .iter()
        .map(|path| {
            let detail = core.get_sample_detail(path).unwrap();
            (path.to_string(), detail.sound_type)
        })
        .collect();
    found.sort();
    found
}

fn expect_sound_types(cases: &[(&str, SoundType)]) {
    let paths: Vec<&str> = cases.iter().map(|(p, _)| *p).collect();
    let mut expected: Vec<(String, SoundType)> =
        cases.iter().map(|(p, t)| (p.to_string(), *t)).collect();
    expected.sort();
    assert_eq!(sound_types_of(&paths), expected);
}

#[test]
fn drum_hits_get_their_sound_type_from_folder_and_file_names() {
    use SoundType::*;
    expect_sound_types(&[
        (
            "V/P/WAV/01. Bass Drum/01. Clean/BD 909 Clean A 01.wav",
            Kick,
        ),
        ("V/P/WAV/Hits/Big kick.wav", Kick),
        ("V/P/WAV/Hits/BD01.wav", Kick),
        ("V/P/WAV/02. Snare Drum/Snare 01.wav", Snare),
        ("V/P/WAV/Hits/SD 909 A.wav", Snare),
        ("V/P/WAV/03. Clap/Clap 01.wav", Clap),
        ("V/P/WAV/Hits/HH 01.wav", Hat),
        ("V/P/WAV/Hits/CH Tight.wav", Hat),
        ("V/P/WAV/Hits/OH Long.wav", Hat),
        ("V/P/WAV/05. Hi Hat/Closed 01.wav", Hat),
        ("V/P/WAV/Hits/HiHat 03.wav", Hat),
        ("V/P/WAV/10. Cymbal/Crash 01.wav", Cymbal),
        ("V/P/WAV/12. Ride/Ride Bell.wav", Cymbal),
        ("V/P/WAV/06. Tom/Tom Lo.wav", Tom),
        ("V/P/WAV/11. Cowbell/Cowbell 01.wav", Perc),
        ("V/P/WAV/07. Shaker & Cabasa/Shaker 1.wav", Perc),
    ]);
}

#[test]
fn tonal_sounds_loops_fx_and_vocals_get_their_sound_type() {
    use SoundType::*;
    expect_sound_types(&[
        ("V/P/WAV/01. Bass/Sub 01.wav", Bass),
        ("V/P/WAV/Synth Bass/Growl C2.wav", Bass),
        ("V/P/WAV/02. Leads/Saw Lead C3.wav", Synth),
        ("V/P/WAV/03. Pads/Warm Strings.wav", Pad),
        ("V/P/WAV/03. Keys/Rhodes C3.wav", Keys),
        ("V/P/WAV/Organs/Tremolo C3.wav", Keys),
        ("V/P/WAV/Loops/120 BPM/Drum Loop 01.wav", Loop),
        ("V/P/WAV/Grooves/Kit 1/Kick 01.wav", Loop),
        ("V/P/WAV/05. FX/Laser 01.wav", Fx),
        ("V/P/WAV/Vox/Hey.wav", Vox),
    ]);
}

#[test]
fn drum_names_from_real_packs_get_their_sound_type() {
    use SoundType::*;
    expect_sound_types(&[
        ("V/606/WAV/02. Kits/02. HardNormal Kit/HHCH-606_36.wav", Hat),
        ("V/606/WAV/02. Kits/02. HardNormal Kit/HHOH-606_36.wav", Hat),
        ("V/Ekko/WAV/Hits/Clean/Charleston Ekko V1.wav", Hat),
        ("V/626/WAV/Hits/20. Cup/Cup 626 Clean 01.wav", Cymbal),
        ("V/Found/WAV/Metal/Cup Large Metal.wav", Other),
        ("V/Lindrum/WAV/Hits/SideStick_Lindrum_01.wav", Perc),
        (
            "V/Linn60/WAV/02. Kits/05. Kicks Snares Hats/Side Stick Clean Linn60 A 19.wav",
            Perc,
        ),
        ("V/Rhythm/WAV/Hits/Tambo_SP-RHYTHM_01.wav", Perc),
        (
            "V/S612/WAV/Kits/05. Glitch Kit/Cowb S612 Glitch B 03.wav",
            Perc,
        ),
        ("V/Ekko/WAV/Hits/Clean/Timbal 1 Ekko V1.wav", Perc),
        ("V/SP1200/WAV/Hits/Timpani_Factory_SP1200_01.wav", Perc),
        (
            "V/Reserve/WAV/02. Kits/06. Voodoo Kit/Djembe Hand Reserve 01.wav",
            Perc,
        ),
        (
            "V/727/WAV/03. Kits/08. Rides & Chimes/Quijada 727 07.wav",
            Perc,
        ),
        (
            "V/727/WAV/01. Clean/01. Hits/Star Chime 727 Clean.wav",
            Perc,
        ),
        (
            "V/727/WAV/01. Clean/01. Hits/Whistle Long 727 Clean.wav",
            Perc,
        ),
        (
            "V/727/WAV/01. Clean/01. Hits/Whistle Short 727 Clean.wav",
            Perc,
        ),
    ]);
}

#[test]
fn keys_loops_and_fx_names_from_real_packs_get_their_sound_type() {
    use SoundType::*;
    expect_sound_types(&[
        (
            "V/DX100/WAV/Pristine Celeste/100_PristineCeleste_DX100_E6.wav",
            Keys,
        ),
        ("V/DX100/WAV/Harpsi FM/100_HarpsiFM_DX100_E6.wav", Keys),
        ("V/DX100/WAV/Digi Pianet/100_DigiPianet_DX100_E6.wav", Keys),
        ("V/Mini/WAV/Harmonium/Mini_Harmonium_A#0.wav", Keys),
        ("V/Mod/WAV/06. Tops/Abyss Top Modular Drums 120.wav", Loop),
        (
            "V/Mod/WAV/06. Tops/Bubble SD Top Modular Drums 90.wav",
            Loop,
        ),
        (
            "V/Synare/WAV/04. Kits/08. Lasers/Quickie Synare Dry 14.wav",
            Fx,
        ),
    ]);
}

#[test]
fn a_synthesizers_name_makes_a_synth_only_when_nothing_else_matches() {
    use SoundType::*;
    expect_sound_types(&[
        ("V/Micro/WAV/MicroMoog 25/SFM-MicroMoog25-100.wav", Synth),
        ("V/Micro/WAV/MicroMoog FX1/SFM-MicroMoogFX1-36.wav", Fx),
        ("V/Micro/WAV/MicroMoog FX4/SFM-MicroMoog-104.wav", Fx),
        ("V/Arp Omni/WAV/Long/Omni Long-10A.wav", Synth),
        ("V/Arp Omni/WAV/Strings/Omni Long-10A.wav", Pad),
    ]);
}

#[test]
fn a_packs_name_decides_the_sound_type_of_its_invented_names() {
    use SoundType::*;
    expect_sound_types(&[
        (
            "V/Synare From Mars/WAV/UFO Babies/UFO Babies Synare Dry 01.wav",
            Fx,
        ),
        ("V/Synare From Mars/WAV/Toms/Tom Synare 01.wav", Tom),
        ("V/Found Sounds From Mars/WAV/Wood/WoodClick-Clean.wav", Fx),
        ("V/Wendel From Mars/WAV/20. Xplo/Xplo Wendel 01.wav", Perc),
        (
            "V/Dr Sample From Mars/WAV/05. Guitar/Muted Strat Dr Sample 01 G1.wav",
            Synth,
        ),
        (
            "V/Trumpet Fragments From Mars/WAV/Breezy Trumpet F2.wav",
            Synth,
        ),
    ]);
}

#[test]
fn a_multisample_in_a_noise_pack_is_still_a_synth() {
    use SoundType::*;
    expect_sound_types(&[
        ("V/Synare From Mars/WAV/Zorp/Zorp C3.wav", Synth),
        ("V/Synare From Mars/WAV/Zorp/Zorp D3.wav", Synth),
        ("V/Synare From Mars/WAV/Zorp/Zorp E3.wav", Synth),
    ]);
}

#[test]
fn vague_words_count_only_when_nothing_else_matches() {
    use SoundType::*;
    expect_sound_types(&[
        ("V/P/WAV/Kits/Perky/Tabla MPC3000 02.wav", Perc),
        ("V/P/WAV/Kits/OG Kit/SS Lindrum Orig 11.wav", Perc),
        ("V/P/WAV/Kits/Tite Kit/MA Jupiter Crunch Hi 03.wav", Perc),
        ("V/P/WAV/Demo/005_JD-800_SYNTHBASS.wav", Bass),
        ("V/P/WAV/Demo/008_MDK_HATOPEN10TRIM.wav", Hat),
        ("V/P/WAV/Snares/Roll 01.wav", Snare),
        ("V/P/WAV/Kits/Cave/Woop MPC2000.wav", Other),
    ]);
}

#[test]
fn an_unmatched_note_of_a_multisample_is_a_synth() {
    let library = LibraryFixture::empty()
        .wav(
            "V/P/WAV/Resonant Flute/88ResonantFlute_SH5_E5.wav",
            WavFormat::MONO_16,
        )
        .wav(
            "V/P/WAV/Resonant Flute/89ResonantFlute_SH5_F5.wav",
            WavFormat::MONO_16,
        )
        .wav(
            "V/P/WAV/Resonant Flute/90ResonantFlute_SH5_F#5.wav",
            WavFormat::MONO_16,
        )
        .wav(
            "V/P/WAV/Resonant Flute/Resonant Flute Demo.wav",
            WavFormat::MONO_16,
        );
    let (_data, core) = scanned(&library);

    let tagging = |file: &str| {
        let id = format!("V/P/WAV/Resonant Flute/{file}");
        let detail = core.get_sample_detail(&id).unwrap();
        let tags: Vec<String> = detail.tags.into_iter().map(|t| t.name).collect();
        (detail.sound_type, tags)
    };
    let synth = (SoundType::Synth, vec!["P".into(), "synth".into()]);
    assert_eq!(tagging("88ResonantFlute_SH5_E5.wav"), synth);
    assert_eq!(tagging("89ResonantFlute_SH5_F5.wav"), synth);
    assert_eq!(tagging("90ResonantFlute_SH5_F#5.wav"), synth);
    assert_eq!(
        tagging("Resonant Flute Demo.wav"),
        (SoundType::Other, vec!["P".into()])
    );
}

#[test]
fn a_keyword_beats_the_multisample_fallback() {
    use SoundType::*;
    expect_sound_types(&[
        ("V/P/WAV/Strings/Warm C3.wav", Pad),
        ("V/P/WAV/Strings/Warm D3.wav", Pad),
        ("V/P/WAV/Strings/Warm E3.wav", Pad),
        ("V/P/WAV/Grand/Piano C3.wav", Keys),
        ("V/P/WAV/Grand/Piano D3.wav", Keys),
        ("V/P/WAV/Grand/Piano E3.wav", Keys),
    ]);
}

#[test]
fn keywords_match_whole_words_only() {
    use SoundType::*;
    expect_sound_types(&[
        // "bd" inside "Abdomen", "hat" inside "Chateau", "tom" inside "Tomato".
        ("V/P/WAV/Misc/Abdomen.wav", Other),
        ("V/P/WAV/Misc/Chateau.wav", Other),
        ("V/P/WAV/Misc/Tomato.wav", Other),
    ]);
}

#[test]
fn samples_with_no_matching_rule_are_other() {
    use SoundType::*;
    expect_sound_types(&[("V/P/WAV/Misc/Thing 01.wav", Other), ("Loose.wav", Other)]);
}

#[test]
fn the_pack_name_does_not_decide_the_sound_type() {
    use SoundType::*;
    expect_sound_types(&[
        ("Vendor/Tom From Mars/WAV/Misc/Thing.wav", Other),
        ("Vendor/Tom From Mars/WAV/Kicks/Thing.wav", Kick),
    ]);
}

#[test]
fn search_matches_sample_name_and_path() {
    let library = LibraryFixture::typical();
    let (_data, core) = scanned(&library);
    let search = |text: &str| {
        let rows = query(
            &core,
            LibraryQuery {
                search: text.into(),
                ..all()
            },
        );
        ids(&rows).into_iter().map(String::from).collect::<Vec<_>>()
    };

    assert_eq!(
        search("lead"),
        vec!["Vendor/SID From Mars/WAV/Leads/Lead 01.wav"]
    );
    // "closed" is only in a folder name; any case matches.
    assert_eq!(
        search("CLOSED"),
        vec!["Vendor/808 From Mars/WAV/Hats/Closed/CH 01.WAV"]
    );
    // Every word must match, in the name or the path.
    assert_eq!(
        search("kicks 02"),
        vec!["Vendor/808 From Mars/WAV/Kicks/Kick 02.wav"]
    );
    // LIKE wildcards are taken literally.
    assert!(search("%").is_empty());
    assert!(search("_").is_empty());
}

fn tagged_library() -> LibraryFixture {
    LibraryFixture::empty()
        .wav("V/Drums A/Kicks/Kick 1.wav", WavFormat::MONO_16)
        .wav("V/Drums A/Kicks/Kick 2.wav", WavFormat::MONO_16)
        .wav("V/Drums A/Snares/Snare 1.wav", WavFormat::MONO_16)
        .wav("V/Drums B/Kicks/Kick 1.wav", WavFormat::MONO_16)
        .wav("V/Drums B/Hats/HH 1.wav", WavFormat::MONO_16)
}

#[test]
fn tag_filters_combine_with_and() {
    let library = tagged_library();
    let (_data, core) = scanned(&library);
    let with_tags = |tags: &[&str]| {
        let rows = query(
            &core,
            LibraryQuery {
                tags: tags.iter().map(|t| t.to_string()).collect(),
                ..all()
            },
        );
        ids(&rows).into_iter().map(String::from).collect::<Vec<_>>()
    };

    assert_eq!(
        with_tags(&["kick"]),
        vec![
            "V/Drums A/Kicks/Kick 1.wav",
            "V/Drums A/Kicks/Kick 2.wav",
            "V/Drums B/Kicks/Kick 1.wav"
        ]
    );
    assert_eq!(
        with_tags(&["kick", "Drums B"]),
        vec!["V/Drums B/Kicks/Kick 1.wav"]
    );
    assert!(with_tags(&["snare", "Drums B"]).is_empty());
}

#[test]
fn pack_and_sound_type_filters_work_alone_and_combined_with_search_and_tags() {
    let library = tagged_library();
    let (_data, core) = scanned(&library);
    let run = |q: LibraryQuery| {
        let rows = query(&core, LibraryQuery { limit: 1000, ..q });
        ids(&rows).into_iter().map(String::from).collect::<Vec<_>>()
    };

    assert_eq!(
        run(LibraryQuery {
            pack: Some("Drums B".into()),
            ..all()
        }),
        vec!["V/Drums B/Hats/HH 1.wav", "V/Drums B/Kicks/Kick 1.wav"]
    );
    assert_eq!(
        run(LibraryQuery {
            sound_type: Some(SoundType::Kick),
            ..all()
        }),
        vec![
            "V/Drums A/Kicks/Kick 1.wav",
            "V/Drums A/Kicks/Kick 2.wav",
            "V/Drums B/Kicks/Kick 1.wav"
        ]
    );
    assert_eq!(
        run(LibraryQuery {
            pack: Some("Drums A".into()),
            sound_type: Some(SoundType::Kick),
            search: "2".into(),
            ..all()
        }),
        vec!["V/Drums A/Kicks/Kick 2.wav"]
    );
    assert_eq!(
        run(LibraryQuery {
            pack: Some("Drums A".into()),
            sound_type: Some(SoundType::Snare),
            tags: vec!["Drums A".into()],
            ..all()
        }),
        vec!["V/Drums A/Snares/Snare 1.wav"]
    );
    assert!(run(LibraryQuery {
        pack: Some("Drums B".into()),
        sound_type: Some(SoundType::Snare),
        ..all()
    })
    .is_empty());
}

#[test]
fn the_library_query_is_paged_and_counts_every_match() {
    let library = tagged_library();
    let (_data, core) = scanned(&library);

    let first = core
        .query_library(&LibraryQuery {
            limit: 2,
            ..LibraryQuery::default()
        })
        .unwrap();
    let rest = core
        .query_library(&LibraryQuery {
            offset: 2,
            limit: 10,
            ..LibraryQuery::default()
        })
        .unwrap();
    assert_eq!((first.total, rest.total), (5, 5));
    assert_eq!(
        ids(&first.rows),
        vec!["V/Drums A/Kicks/Kick 1.wav", "V/Drums A/Kicks/Kick 2.wav"]
    );
    assert_eq!(
        ids(&rest.rows),
        vec![
            "V/Drums A/Snares/Snare 1.wav",
            "V/Drums B/Hats/HH 1.wav",
            "V/Drums B/Kicks/Kick 1.wav"
        ]
    );

    let kicks = core
        .query_library(&LibraryQuery {
            sound_type: Some(SoundType::Kick),
            limit: 1,
            ..LibraryQuery::default()
        })
        .unwrap();
    assert_eq!((kicks.rows.len(), kicks.total), (1, 3));
}

#[test]
fn the_filters_offer_the_tags_packs_and_sound_types_in_the_library() {
    let library = tagged_library();
    let (_data, core) = scanned(&library);

    let filters = core.library_filters().unwrap();
    assert_eq!(filters.packs, vec!["Drums A", "Drums B"]);
    assert_eq!(
        filters.tags,
        vec!["Drums A", "Drums B", "hat", "kick", "snare"]
    );
    assert_eq!(
        filters.sound_types,
        vec![SoundType::Kick, SoundType::Snare, SoundType::Hat]
    );
}

#[test]
fn a_rescan_regenerates_auto_tags_for_what_is_there_now() {
    let library = tagged_library();
    let (_data, core) = scanned(&library);
    std::fs::remove_dir_all(library.root().join("V/Drums B")).unwrap();
    core.rescan().unwrap();
    core.rescan().unwrap();

    let filters = core.library_filters().unwrap();
    assert_eq!(filters.tags, vec!["Drums A", "kick", "snare"]);
    let rows = query(&core, all());
    let kick = rows
        .iter()
        .find(|r| r.id == "V/Drums A/Kicks/Kick 1.wav")
        .unwrap();
    assert_eq!(auto_tags(kick), vec!["Drums A", "kick"]);
    assert_eq!(kick.sound_type, SoundType::Kick);
}

#[test]
fn sound_type_and_tags_serialize_for_the_ui() {
    let library = tagged_library();
    let (_data, core) = scanned(&library);
    let page = core
        .query_library(&LibraryQuery {
            sound_type: Some(SoundType::Hat),
            limit: 1,
            ..LibraryQuery::default()
        })
        .unwrap();
    let json = serde_json::to_value(&page).unwrap();
    assert_eq!(json["total"], 1);
    assert_eq!(json["rows"][0]["sound_type"], "HAT");
    assert_eq!(
        json["rows"][0]["tags"][0],
        serde_json::json!({"name": "Drums B", "source": "auto"})
    );
    let query: LibraryQuery =
        serde_json::from_value(serde_json::json!({"sound_type": "KICK", "limit": 5})).unwrap();
    assert_eq!(query.sound_type, Some(SoundType::Kick));
}
