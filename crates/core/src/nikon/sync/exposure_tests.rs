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
    let neutral =
        exchange::tests::sample().replace("<rdf:Description ", "<rdf:Description rdf:about=\"\" ");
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
        neutral.replace("1.11 W", "1.12 W"),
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

#[derive(Clone, Copy, PartialEq)]
enum Exchange {
    Existing,
    Create,
    CreateThenChangeOnlyGain,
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
    let initial = exchange != Exchange::Existing;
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
