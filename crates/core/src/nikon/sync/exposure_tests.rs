use super::*;

#[test]
fn sync_scope_requires_the_corresponding_camera_evidence() {
    let mut photo = crate::photo::Photo {
        make: "NIKON CORPORATION".into(),
        ..Default::default()
    };
    for model in [
        "NIKON 1 J1",
        "NIKON D90",
        "NIKON D700",
        "NIKON Z 6",
        "NIKON Z 50",
        "NIKON Z 5",
        "NIKON Z 8",
        "NIKON Z50_2",
        "NIKON Z 30",
        "NIKON Z 9",
    ] {
        photo.model = model.into();
        for scope in [
            Scope::Exposure,
            Scope::Selection,
            Scope::Both,
            Scope::Curves,
            Scope::ExposureCurves,
            Scope::SelectionCurves,
            Scope::All,
        ] {
            assert_eq!(
                scope.supported_on(&photo),
                model == "NIKON Z 30"
                    || (model != "NIKON Z 9"
                        && matches!(scope, Scope::Exposure | Scope::Selection | Scope::Both))
            );
        }
    }
    photo.model = "NIKON Z 8".into();
    photo.make.clear();
    assert!(!Scope::Exposure.supported_on(&photo));
}

#[test]
fn subject_transition_requires_exact_prior_bytes_and_a_changed_exposure() {
    let subject = "core-sidear-tags/1.0";
    for (sample, bad_ver) in [
        (exchange::tests::sample(), ("1.11 W", "1.12 W")),
        (exchange::tests::sample_mac(), ("1.10 M", "1.11 M")),
    ] {
        let neutral = sample.replace("<rdf:Description ", "<rdf:Description rdf:about=\"\" ");
        let prior = neutral.replace("rdf:about=\"\"", &format!("rdf:about=\"{subject}\""));
        let agreement = |text: &str, hundredths| Agreement {
            version: 1,
            scope: Scope::Exposure,
            marks: None,
            curves: None,
            photo: "photo".into(),
            other_fields: digest(text.as_bytes()),
            hundredths,
        };
        let old = agreement(&prior, 50);
        let current = agreement(&neutral, 51);
        assert!(exposure_subject_changed(&old, &current, &neutral));
        assert!(!exposure_subject_changed(&current, &old, &prior));
        assert!(!exposure_subject_changed(
            &old,
            &agreement(&neutral, 50),
            &neutral
        ));
        for changed in [
            neutral.replace("123", "456"),
            neutral.replace(bad_ver.0, bad_ver.1),
            neutral.replace("about=\"\"", "about=\"other\""),
            neutral.replace("about=\"\"", "about=\"\" "),
            neutral.replace("unknown", "another"),
            neutral.replace("end=\"w\"", "end=\"r\""),
        ] {
            assert!(!exposure_subject_changed(
                &old,
                &agreement(&changed, 51),
                &changed
            ));
        }
        let mut other = agreement(&neutral, 51);
        other.scope = Scope::Both;
        assert!(!exposure_subject_changed(&old, &other, &neutral));
        let mut combined = old;
        combined.scope = Scope::Both;
        combined.marks = Some(Marks {
            rating: 4,
            label: 6,
        });
        other.marks = combined.marks;
        assert!(exposure_subject_changed(&combined, &other, &neutral));
        other.marks = Some(Marks {
            rating: 4,
            label: 7,
        });
        assert!(!exposure_subject_changed(&combined, &other, &neutral));
    }
}

#[test]
#[ignore = "requires local Mac NX Studio 1.10.1 Z30 QA fixtures in NEFKON_MAC_SIDECARS"]
fn mac_110_observed_z30_sidecars_round_trip_without_forging_version() -> Result<()> {
    let dir = PathBuf::from(
        std::env::var_os("NEFKON_MAC_SIDECARS").ok_or("missing NEFKON_MAC_SIDECARS")?,
    );
    let source_nef = dir.join("Z30.NEF");
    let s1 = fs::read_to_string(dir.join("sidecars/01-ev050/NKSC_PARAM/Z30.NEF.nksc"))?;
    let s2 = fs::read_to_string(dir.join("sidecars/02-ev050-2-red/NKSC_PARAM/Z30.NEF.nksc"))?;
    let s3 = fs::read_to_string(dir.join("sidecars/03-ev050-4-blue/NKSC_PARAM/Z30.NEF.nksc"))?;
    let s4 = fs::read_to_string(dir.join("sidecars/04-ev051-4-blue/NKSC_PARAM/Z30.NEF.nksc"))?;
    let nef_hash = identity(&source_nef)?;

    let work = tempfile::tempdir()?;
    let photo = work.path().join("Z30.NEF");
    let sidecar = sidecar_for(&photo).unwrap();
    fs::create_dir_all(sidecar.parent().unwrap())?;
    fs::copy(&source_nef, &photo)?;

    // 1. All four real Mac 1.10 M sidecars have nik::LevelsCurves active=false with neutral defaults.
    let mut curved_edit = Edits::default();
    curved_edit.free_curves[0].active = true;
    curved_edit.free_curves[0].insert([0.5, 0.625]).unwrap();
    for (name, raw_xml) in [
        ("01-ev050", &s1),
        ("02-ev050-2-red", &s2),
        ("03-ev050-4-blue", &s3),
        ("04-ev051-4-blue", &s4),
    ] {
        fs::write(&sidecar, raw_xml)?;
        let snap = Snapshot::open(&sidecar)?;
        let curve_info = snap.inspect_curves()?;
        assert_eq!(curve_info.state, CurveState::InactiveStraight, "{name}");
        assert_eq!(curve_info.app_version, "1.10 M", "{name}");
        assert!(curve_info.writable(), "{name}");
        assert!(curve_info.curves.is_straight(), "{name}");
        let photo_copy = snap.copy_with_curves(
            &photo,
            &curved_edit,
            &work.path().join(format!("curve-{name}")),
        )?;
        let written = Snapshot::open(&sidecar_for(&photo_copy).unwrap())?;
        assert_eq!(written.curves()?, CurveSet::from_edits(&curved_edit)?);
        assert_eq!(written.fields, snap.fields);
        assert_eq!(fs::read_to_string(&sidecar)?, *raw_xml);
    }

    // 2. Step 02 -> Step 03: changing 2-star red to 4-star blue matches Mac NX Studio output byte-for-byte.
    fs::write(&sidecar, &s2)?;
    let snap2 = Snapshot::open(&sidecar)?;
    assert_eq!(snap2.selection_source(&photo)?, SelectionSource::Studio);
    assert_eq!(
        snap2.marks()?,
        Marks {
            rating: 2,
            label: 1
        }
    );
    let copy_marks = snap2.copy_with_marks(
        &photo,
        Marks {
            rating: 4,
            label: 6,
        },
        &work.path().join("copy-marks"),
    )?;
    assert_eq!(fs::read_to_string(sidecar_for(&copy_marks).unwrap())?, s3);
    assert_eq!(identity(&copy_marks)?, nef_hash);

    // 2. Step 03 -> Step 04: changing exposure preserves 1.10 M, LF, 4-star blue, and all 39 filters.
    fs::write(&sidecar, &s3)?;
    let snap3 = Snapshot::open(&sidecar)?;
    let copy_ev = snap3.copy_with_exposure(&photo, 0.75, &work.path().join("copy-ev"))?;
    let written_ev = fs::read_to_string(sidecar_for(&copy_ev).unwrap())?;
    assert!(written_ev.contains("<sdc:appversion>1.10 M</sdc:appversion>"));
    assert!(!written_ev.contains('\r'));
    assert_eq!(
        written_ev,
        s3.replace(
            "&lt;Gain&gt;0.5&lt;/Gain&gt;",
            "&lt;Gain&gt;0.75&lt;/Gain&gt;"
        )
    );
    assert_eq!(identity(&copy_ev)?, nef_hash);

    // 3. Step 04 -> selection-only write preserves NX Studio's exact Gain spelling `0.51000005006790161`.
    let root = work.path().join("settings-sel");
    set_mode(&root, Mode::Automatic)?;
    fs::write(&sidecar, &s4)?;
    let snap4 = Snapshot::open(&sidecar)?;
    let local_sel = Edits {
        ev: 2.25,
        rating: 2,
        label: 1,
        saturation: 0.35,
        ..Default::default()
    };
    let rec = recipe::save(&photo, &Default::default(), local_sel)?;
    let plan = Plan::inspect_scope(&root, &photo, local_sel, &snap4, Some(Scope::Selection))?;
    assert_eq!(plan.state(), State::Unlinked);
    let saved = plan.commit(&snap4, &rec, Direction::SendLocal, false)?;
    assert_eq!(fs::read_to_string(saved.backup.unwrap())?, s4);
    let written_sel = fs::read_to_string(&sidecar)?;
    assert!(written_sel.contains("&lt;Gain&gt;0.51000005006790161&lt;/Gain&gt;"));
    assert!(written_sel.contains("<sdc:appversion>1.10 M</sdc:appversion>"));
    assert_eq!(
        Snapshot::open(&sidecar)?.marks()?,
        Marks {
            rating: 2,
            label: 1
        }
    );

    // 4. Step 01 -> initial selection creation, followed by real Mac NX Studio 02 & 03 & 04 returns!
    let root_init = work.path().join("settings-init");
    set_mode(&root_init, Mode::Automatic)?;
    fs::write(&sidecar, &s1)?;
    let snap1 = Snapshot::open(&sidecar)?;
    assert_eq!(snap1.selection_source(&photo)?, SelectionSource::Initial);
    let local_init = Edits {
        ev: 0.50,
        rating: 2,
        label: 1,
        saturation: 0.4,
        ..Default::default()
    };
    let rec = recipe::save(&photo, &saved.recipe, local_init)?;
    let plan = Plan::inspect_scope(&root_init, &photo, local_init, &snap1, Some(Scope::Both))?;
    assert!(plan.starts_selection());
    let created = plan.commit(&snap1, &rec, Direction::SendLocal, false)?;
    let after_create = Snapshot::open(&sidecar)?;
    assert_eq!(
        after_create.selection_source(&photo)?,
        SelectionSource::WithCameraDefaults
    );
    assert!(
        after_create
            .xml
            .contains("<sdc:appversion>1.10 M</sdc:appversion>")
    );
    assert!(!after_create.xml.contains('\r'));

    // Real Mac NX Studio step 03 (stripped camera defaults + empty rdf:about + 4-star blue):
    fs::write(&sidecar, &s3)?;
    let snap3_return = Snapshot::open(&sidecar)?;
    let incoming3 = Plan::inspect(&root_init, &photo, local_init, &snap3_return)?;
    assert_eq!(incoming3.state(), State::Incoming);
    let applied3 = incoming3.commit(&snap3_return, &created.recipe, Direction::TakeNikon, true)?;
    assert_eq!(
        (
            applied3.edits.ev,
            applied3.edits.rating,
            applied3.edits.label,
            applied3.edits.saturation
        ),
        (0.50, 4, 6, 0.4)
    );

    // Real Mac NX Studio step 04 (exposure +0.51 EV, 4-star blue intact):
    fs::write(&sidecar, &s4)?;
    let snap4_return = Snapshot::open(&sidecar)?;
    let incoming4 = Plan::inspect(&root_init, &photo, applied3.edits, &snap4_return)?;
    assert_eq!(incoming4.state(), State::Incoming);
    let applied4 = incoming4.commit(&snap4_return, &applied3.recipe, Direction::TakeNikon, true)?;
    assert_eq!(
        (
            applied4.edits.ev,
            applied4.edits.rating,
            applied4.edits.label,
            applied4.edits.saturation
        ),
        (0.51, 4, 6, 0.4)
    );
    assert_eq!(identity(&photo)?, nef_hash);
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
enum Exchange {
    Existing,
    Rename,
    Move,
    CrossVolume,
    Create,
    CreateThenChangeOnlyGain,
}

#[test]
#[ignore = "requires Windows NX Studio 1.11.0 packets and original NEFs"]
fn rename_and_resume_across_verified_cameras() -> Result<()> {
    replay_round_trips(Scope::Both, Exchange::Rename)
}

#[test]
#[ignore = "requires Windows NX Studio 1.11.0 packets and original NEFs"]
fn move_and_resume_across_verified_cameras() -> Result<()> {
    replay_round_trips(Scope::Both, Exchange::Move)
}

#[test]
#[cfg(windows)]
#[ignore = "requires a separate NTFS volume and NX Studio 1.11.0 samples"]
fn cross_volume_and_resume_across_verified_cameras() -> Result<()> {
    replay_round_trips(Scope::Both, Exchange::CrossVolume)
}

#[test]
#[ignore = "requires the local NX Studio 1.11.0 exposure exchange set"]
fn exposure_round_trip_across_verified_cameras() -> Result<()> {
    replay_round_trips(Scope::Exposure, Exchange::Existing)
}

#[test]
#[ignore = "requires the local NX Studio 1.11.0 rating and label exchange set"]
fn selection_round_trip_across_verified_cameras() -> Result<()> {
    replay_round_trips(Scope::Selection, Exchange::Existing)?;
    replay_round_trips(Scope::Both, Exchange::Existing)
}

#[test]
#[ignore = "requires first-write records and their Windows NX Studio 1.11.0 returns"]
fn initial_selection_round_trip_across_verified_cameras() -> Result<()> {
    replay_round_trips(Scope::Selection, Exchange::Create)?;
    replay_round_trips(Scope::Both, Exchange::Create)
}

#[test]
#[ignore = "requires the NX Studio exposure-only response to the combined first write"]
fn gain_only_round_trip_across_verified_cameras() -> Result<()> {
    replay_round_trips(Scope::Both, Exchange::CreateThenChangeOnlyGain)
}

fn replay_round_trips(scope: Scope, exchange: Exchange) -> Result<()> {
    let initial = matches!(
        exchange,
        Exchange::Create | Exchange::CreateThenChangeOnlyGain
    );
    let change_marks = scope.selection() && exchange != Exchange::CreateThenChangeOnlyGain;
    let fixtures = PathBuf::from(
        std::env::var_os("NEFKON_EXPOSURE_CASES").ok_or("missing exposure examples")?,
    );
    let work = tempfile::tempdir()?;
    let root = work.path().join("settings");
    set_mode(&root, Mode::Automatic)?;
    for (id, sent) in [
        (1017, 50),
        (1325, -50),
        (2249, 75),
        (2251, -75),
        (3582, 25),
        (3648, -25),
        (4136, 100),
        (5812, 35),
        (6617, -100),
        (7765, 125),
        (7768, -125),
    ] {
        let name = format!("DSC_{id}.NEF");
        let file = format!("{name}.nksc");
        let photo = work.path().join(&name);
        let path = sidecar_for(&photo).unwrap();
        let (input, response, outbound) = match (scope, initial) {
            (Scope::Exposure, false) => ("Photos", "InteropReturn", "Forward"),
            (Scope::Selection, false) => ("Selection/Photos", "SelectionReturn", "MarksOnly"),
            (Scope::Both, false) => ("Selection/Photos", "SelectionReturn", "Forward"),
            (Scope::Selection, true) => ("Photos", "OriginSelection", "Forward"),
            (Scope::Both, true) => ("Photos", "OriginCombined", "Forward"),
            _ => unreachable!(),
        };
        let input = fixtures.join(input);
        let forwarded = fs::read(fixtures.join(response).join(outbound).join(&file))?;
        let response = fixtures.join(if exchange == Exchange::CreateThenChangeOnlyGain {
            "OriginEvOnly"
        } else {
            response
        });
        let original = fs::read(input.join("NKSC_PARAM").join(&file))?;
        let returned = fs::read(response.join("Photos/NKSC_PARAM").join(&file))?;
        fs::copy(input.join(&name), &photo)?;
        let before = identity(&photo)?;
        assert_eq!(before, identity(&response.join("Photos").join(&name))?);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(&path, &original)?;
        let packet = Snapshot::open(&path)?;
        assert_eq!(
            hundredths(packet.fields().exposure_ev.unwrap())?,
            if scope.selection() && !initial {
                sent + 1
            } else {
                1
            }
        );
        if scope.selection() && !initial {
            assert_eq!(
                packet.marks()?,
                Marks {
                    rating: 2,
                    label: 1
                }
            );
        } else {
            assert_eq!(packet.selection_source(&photo)?, SelectionSource::Initial);
            // Do not manufacture an empty association from a first exposure save.
            for requested in [Scope::Selection, Scope::Both] {
                assert!(
                    Plan::inspect_scope(&root, &photo, Edits::default(), &packet, Some(requested))
                        .is_err()
                );
            }
        }
        let local = Edits {
            ev: if scope.exposure() {
                sent as f32 / 100.
            } else {
                2.5
            },
            rating: 4,
            label: if scope.selection() { 6 } else { 9 },
            saturation: 0.5,
            ..Default::default()
        };
        if id != 5812 {
            for requested in [
                Scope::Curves,
                Scope::ExposureCurves,
                Scope::SelectionCurves,
                Scope::All,
            ] {
                assert!(
                    Plan::inspect_scope(&root, &photo, local, &packet, Some(requested)).is_err()
                );
            }
        }
        let recipe = recipe::save(&photo, &Default::default(), local)?;
        let plan = Plan::inspect_scope(
            &root,
            &photo,
            local,
            &packet,
            scope.selection().then_some(scope),
        )?;
        assert_eq!(plan.scope(), scope);
        assert_eq!(plan.state(), State::Unlinked);
        assert_eq!(plan.starts_selection(), initial);
        if initial {
            assert!(
                plan.commit(&packet, &recipe, Direction::TakeNikon, false)
                    .is_err()
            );
            assert!(
                plan.commit(&packet, &recipe, Direction::SendLocal, true)
                    .is_err()
            );
            assert_eq!(fs::read(&path)?, original);
        }
        let outgoing = plan.commit(&packet, &recipe, Direction::SendLocal, false)?;
        assert_eq!(fs::read(&path)?, forwarded);
        assert_eq!(fs::read(outgoing.backup.unwrap())?, original);
        if initial {
            let written = Snapshot::open(&path)?;
            let expected = if matches!(id, 1017 | 1325 | 2249 | 2251) {
                SelectionSource::Studio
            } else {
                SelectionSource::WithCameraDefaults
            };
            assert_eq!(written.selection_source(&photo)?, expected);
            let linked = Plan::inspect(&root, &photo, local, &written)?;
            assert_eq!(linked.state(), State::Equal);
            assert!(linked.unchanged());
            assert!(Plan::inspect(&root, &photo, local, &packet).is_err());
        }
        let (photo, path) = if exchange == Exchange::Rename {
            let name = format!("续修_{id}.NEF");
            let dst = photo.with_file_name(&name);
            let inspect = || RenamePlan::inspect(Some(&root), &photo);
            let prior = fs::read(record(&root, &photo)?)?;
            assert_eq!(inspect()?.linked_scope(), Some(scope));
            assert!(inspect()?.commit(&name, true).is_err());
            assert!(inspect()?.commit_with_link(&name, false, true).is_err());
            let pending = inspect()?;
            fs::write(record(&root, &dst)?, "foreign")?;
            assert!(pending.commit_with_link(&name, true, true).is_err());
            assert_eq!(fs::read(record(&root, &dst)?)?, b"foreign");
            unlink(&root, &dst)?;
            let pending = inspect()?;
            let edited = recipe::save(
                &photo,
                &outgoing.recipe,
                Edits {
                    saturation: 0.3,
                    ..local
                },
            )?;
            assert!(pending.commit_with_link(&name, true, true).is_err());
            recipe::save(&photo, &edited, local)?;
            assert_eq!(inspect()?.commit_with_link(&name, true, true)?, dst);
            assert!(!photo.exists() && !path.exists() && !linked(&root, &photo)?);
            assert_eq!(fs::read(record(&root, &dst)?)?, prior);
            outgoing.recipe.verify(&dst)?;
            let new_path = sidecar_for(&dst).unwrap();
            assert_eq!(fs::read(&new_path)?, forwarded);
            (dst, new_path)
        } else if matches!(exchange, Exchange::Move | Exchange::CrossVolume) {
            let other = if exchange == Exchange::CrossVolume {
                let dir = tempfile::tempdir_in(
                    std::env::var_os("NEFKON_OTHER_VOLUME").ok_or("missing separate volume")?,
                )?;
                let err = fs::hard_link(&photo, dir.path().join("probe")).unwrap_err();
                assert_eq!(err.kind(), std::io::ErrorKind::CrossesDevices);
                Some(dir)
            } else {
                None
            };
            let folder = other.as_ref().unwrap_or(&work).path().join("归档");
            fs::create_dir_all(&folder)?;
            let target = folder.join(&name);
            let inspect = || RenamePlan::inspect(Some(&root), &photo);
            let prior = fs::read(record(&root, &photo)?)?;
            assert!(inspect()?.move_to(&folder, true, false).is_err());
            assert!(inspect()?.move_to(&folder, false, true).is_err());
            let new_path = sidecar_for(&target).unwrap();
            fs::create_dir_all(new_path.parent().unwrap())?;
            fs::write(&new_path, b"foreign")?;
            assert!(inspect()?.move_to(&folder, true, true).is_err());
            assert_eq!(fs::read(&new_path)?, b"foreign");
            fs::remove_file(&new_path)?;
            assert_eq!(inspect()?.move_to(&folder, true, true)?, target);
            assert!(!photo.exists() && !path.exists() && !linked(&root, &photo)?);
            assert_eq!(fs::read(record(&root, &target)?)?, prior);
            outgoing.recipe.verify(&target)?;
            assert_eq!(fs::read(&new_path)?, forwarded);
            if let Some(other) = other {
                let back =
                    RenamePlan::inspect(Some(&root), &target)?.move_to(work.path(), true, true)?;
                assert_eq!(back, photo);
                assert!(!target.exists() && !new_path.exists() && !linked(&root, &target)?);
                assert_eq!(fs::read(record(&root, &photo)?)?, prior);
                other.close()?;
                (photo, path)
            } else {
                (target, new_path)
            }
        } else {
            (photo, path)
        };
        fs::write(&path, &returned)?;
        let packet = Snapshot::open(&path)?;
        if initial {
            let mut altered = Snapshot::open(&path)?;
            altered.xml = altered.xml.replacen("<nine:Trim>", "<nine:Trim> ", 1);
            assert_ne!(altered.xml, packet.xml);
            let other = Plan::inspect(&root, &photo, local, &altered)?;
            assert_eq!(other.state(), State::OtherChanges);
            assert!(
                other
                    .commit(&altered, &outgoing.recipe, Direction::TakeNikon, true)
                    .is_err()
            );
        }
        let incoming = Plan::inspect(&root, &photo, local, &packet)?;
        assert_eq!(incoming.state(), State::Incoming, "{id}");
        assert_eq!(incoming.scope(), scope);
        let divergent = if scope.selection() {
            Edits { rating: 5, ..local }
        } else {
            Edits { ev: 2., ..local }
        };
        let conflict = Plan::inspect(&root, &photo, divergent, &packet)?;
        assert_eq!(conflict.state(), State::Conflict);
        assert!(
            conflict
                .commit(&packet, &outgoing.recipe, Direction::TakeNikon, true)
                .is_err()
        );
        assert_eq!(fs::read(&path)?, returned);
        assert_eq!(recipe::load(&photo)?.1, Some(local));
        let saved = incoming.commit(&packet, &outgoing.recipe, Direction::TakeNikon, true)?;
        assert_eq!(
            saved.edits,
            Edits {
                ev: if scope.exposure() {
                    (sent + 1) as f32 / 100.
                } else {
                    local.ev
                },
                rating: if change_marks { 3 } else { local.rating },
                label: if change_marks { 7 } else { local.label },
                ..local
            }
        );
        assert_eq!(recipe::load(&photo)?.1, Some(saved.edits));
        assert_eq!(fs::read(&path)?, returned);
        assert!(Plan::inspect(&root, &photo, saved.edits, &packet)?.unchanged());
        assert_eq!(identity(&photo)?, before);
    }
    Ok(())
}

#[test]
#[ignore = "requires NX Studio 1.10.1 Z30 A/B/C/D captures"]
fn mac_curve_capture_roundtrip() -> Result<()> {
    let dir = PathBuf::from(std::env::var_os("NEFKON_MAC_CURVES").ok_or("missing captures")?);
    let tmp = tempfile::tempdir()?;
    let photo = tmp.path().join("Z30.NEF");
    fs::copy(dir.join("photos/Z30.NEF"), &photo)?;
    let sidecar = sidecar_for(&photo).unwrap();
    fs::create_dir_all(sidecar.parent().unwrap())?;
    let root = tmp.path().join("settings");
    fs::copy(dir.join("curves/A.nksc"), &sidecar)?;
    let mut recipe = recipe::Snapshot::default();
    for name in ["B", "C", "D", "B"] {
        let target = Snapshot::open(&dir.join(format!("curves/{name}.nksc")))?;
        let edit = target.curves()?.apply(Edits::default())?;
        recipe = recipe::save(&photo, &recipe, edit)?;
        let before = Snapshot::open(&sidecar)?;
        let plan = Plan::inspect_scope(&root, &photo, edit, &before, Some(Scope::Curves))?;
        let saved = plan.commit(&before, &recipe, Direction::SendLocal, false)?;
        assert_eq!(fs::read_to_string(saved.backup.unwrap())?, before.xml);
        let after = Snapshot::open(&sidecar)?;
        assert!(
            after.xml == target.xml,
            "sidecar differs from capture {name}"
        );
        assert_eq!(
            Plan::inspect(&root, &photo, edit, &after)?.state(),
            State::Equal
        );
    }
    assert_eq!(identity(&photo)?, identity(&dir.join("photos/Z30.NEF"))?);
    Ok(())
}
