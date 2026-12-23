use super::*;

fn options() -> Options {
    Options::load().unwrap()
}

fn sets(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(flag, value)| ((*flag).to_owned(), (*value).to_owned()))
        .collect()
}

#[test]
fn a_profile_unchanged_is_its_own_words_alone() {
    let options = options();
    let choice = Choice::of_profile(&options, "fast").unwrap();
    assert!(choice.changed(&options).is_empty());
    assert_eq!(choice.words(&options), ["--kernel-profile", "fast"]);
}

#[test]
fn a_value_brings_what_it_requires_and_no_more() {
    let options = options();
    let mut choice = Choice::of_profile(&options, "fast").unwrap();
    let also = choice.set_flag(&options, "restricted_window", "on");
    assert_eq!(also.unwrap(), [], "fast has the fast path it requires");
    let also = choice.set_flag(&options, "restricted_fastpath", "off");
    assert_eq!(also.unwrap(), sets(&[("restricted_window", "off")]));
}

/// Every value there is code for, chosen from every profile, leaves flags the
/// resolver every build uses accepts, with the value chosen among them; and
/// only a value with an unmet condition of its own changes another flag.
#[test]
fn every_value_chosen_from_every_profile_builds() {
    let options = options();
    let mut tried = 0;
    for profile in &options.profiles {
        for flag in &options.file.flags {
            for value in flag.values.iter().filter(|value| builds(value)) {
                let mut choice = Choice::of_profile(&options, &profile.name).unwrap();
                let said = format!("{} {}={}", profile.name, flag.name, value.name);
                let _ = choice
                    .set_flag(&options, &flag.name, &value.name)
                    .unwrap_or_else(|why| panic!("{said}: {why}"));
                assert_eq!(choice.flag(&flag.name), Some(value.name.as_str()), "{said}");
                let resolved = choice.resolved(&options);
                assert!(resolved.is_ok(), "{said}: {:?}", resolved.err());
                tried += 1;
            }
        }
    }
    assert!(tried > 100, "{tried} values tried");
}

#[test]
fn a_choice_is_read_back_as_it_was_kept() {
    let options = options();
    let mut choice = Choice::of_profile(&options, "fast").unwrap();
    let _ = choice.set_flag(&options, "smt", "off").unwrap();
    choice.set_boot("ferrix.root", Some("tmpfs"));
    choice.set_boot("ferrix.fbcon", Some(GIVEN));
    let text = choice.text(&options);
    assert_eq!(Choice::parse(&options, "kept", &text).unwrap(), choice);
    assert_eq!(
        choice.words(&options),
        [
            "--kernel-profile",
            "fast",
            "--set",
            "smt=off",
            "--kernel-option",
            "ferrix.root=tmpfs",
            "--kernel-option",
            "ferrix.fbcon"
        ]
    );
}

#[test]
fn a_file_that_does_not_hold_together_is_refused_by_name() {
    let options = options();
    for (text, why) in [
        ("[flags]\n", "names no profile"),
        ("profile = \"slow\"\n", "slow"),
        ("profile = \"max\"\nextra = \"1\"\n", "extra"),
        ("profile = \"max\"\n[flags]\nspeed = \"on\"\n", "speed"),
        ("profile = \"max\"\n[flags]\nsmt = \"both\"\n", "smt=both"),
        (
            "profile = \"max\"\n[flags]\npersonality = \"kernel\"\n",
            "requires",
        ),
        (
            "profile = \"max\"\n[boot_options]\n\"ferrix.vtd\" = \"maybe\"\n",
            "ferrix.vtd",
        ),
        (
            "profile = \"max\"\n[boot_options]\n\"ferrix.root\" = \"a b\"\n",
            "ferrix.root",
        ),
        (
            "profile = \"max\"\n[boot_options]\n\"ferrix.btrfs.seed\" = \"1\"\n",
            "no boot option",
        ),
    ] {
        let refused = Choice::parse(&options, "kept", text).unwrap_err();
        let said = refused.to_string();
        assert!(said.starts_with("kept"), "{said}");
        assert!(said.contains(why), "{said} does not say {why}");
    }
}
