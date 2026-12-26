use crate::tier::Tier;

#[test]
fn tiers_parse_in_either_spelling() {
    assert_eq!(Tier::parse("t0"), Ok(Tier::T0));
    assert_eq!(Tier::parse("T1"), Ok(Tier::T1));
    assert_eq!(Tier::parse("2"), Ok(Tier::T2));
    assert_eq!(Tier::parse("t3"), Ok(Tier::T3));
}

#[test]
fn anything_else_is_refused_with_the_valid_values() {
    for bad in ["", "t4", "tt1", "tier1", "-1"] {
        let message = Tier::parse(bad).unwrap_err();
        assert!(message.contains("t0, t1, t2 or t3"), "{bad}: {message}");
    }
}

#[test]
fn tiers_are_ordered_and_print_their_name() {
    assert!(Tier::T0 < Tier::T1 && Tier::T1 < Tier::T2 && Tier::T2 < Tier::T3);
    assert_eq!(Tier::T2.to_string(), "t2");
}
