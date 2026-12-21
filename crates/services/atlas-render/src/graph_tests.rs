//! Tests of the frame graph compile step: derived order, culling, capability gating, lifetimes,
//! aliasing, pass merging and the JSON dump.

use atlas_rhi::TextureFormat;
use proptest::prelude::*;

use crate::graph::{Capabilities, DeviceCaps, FrameGraph, Size, TexDesc, Tier};

const HDR: TextureFormat = TextureFormat::Rgba16Float;
const LDR: TextureFormat = TextureFormat::Rgba8Unorm;

fn color(format: TextureFormat) -> TexDesc {
    TexDesc::new(format, Size::Target, 1)
}

fn depth() -> TexDesc {
    TexDesc::new(TextureFormat::Depth32Float, Size::Target, 1)
}

fn device() -> DeviceCaps {
    DeviceCaps::new(Capabilities::ALL, Tier::T4)
}

fn names(graph: &FrameGraph, device: DeviceCaps) -> Vec<String> {
    let compiled = graph.compile(device).unwrap();
    compiled
        .pass_order()
        .iter()
        .map(|n| (*n).to_owned())
        .collect()
}

fn error(graph: &FrameGraph, device: DeviceCaps) -> String {
    graph
        .compile(device)
        .expect_err("compile must fail")
        .to_string()
}

#[test]
fn the_order_comes_from_the_resources_not_from_the_order_of_declaration() {
    let mut g = FrameGraph::new();
    let out = g.import("target", color(LDR));
    let hdr = g.transient("hdr", color(HDR));
    // Declared backwards on purpose.
    g.pass("post").sample(hdr).color(out).add().unwrap();
    g.pass("scene").color(hdr).add().unwrap();
    g.mark_output(out);
    assert_eq!(names(&g, device()), ["scene", "post"]);
}

#[test]
fn writers_of_one_resource_keep_their_declaration_order_and_come_before_its_readers() {
    let mut g = FrameGraph::new();
    let out = g.import("target", color(LDR));
    let z = g.transient("depth", depth());
    g.pass("scene").color(out).depth(z).add().unwrap();
    g.pass("lines").color(out).depth(z).add().unwrap();
    g.pass("overlay").color(out).add().unwrap();
    g.mark_output(out);
    assert_eq!(names(&g, device()), ["scene", "lines", "overlay"]);

    let mut h = FrameGraph::new();
    let out = h.import("target", color(LDR));
    let tmp = h.transient("tmp", color(HDR));
    h.pass("reader").sample(tmp).color(out).add().unwrap();
    h.pass("second writer").color(tmp).add().unwrap();
    h.pass("first writer").color(tmp).add().unwrap();
    h.mark_output(out);
    assert_eq!(
        names(&h, device()),
        ["second writer", "first writer", "reader"],
        "both writers first, in the order they were declared"
    );
}

#[test]
fn a_pass_nobody_needs_is_culled_and_a_side_effect_or_an_output_keeps_its_chain() {
    let mut g = FrameGraph::new();
    let out = g.import("target", color(LDR));
    let unused = g.transient("unused", color(HDR));
    let hdr = g.transient("hdr", color(HDR));
    g.pass("scene").color(hdr).add().unwrap();
    g.pass("post").sample(hdr).color(out).add().unwrap();
    g.pass("waste").color(unused).add().unwrap();
    g.pass("capture").sample(hdr).side_effect().add().unwrap();
    g.mark_output(out);
    let compiled = g.compile(device()).unwrap();
    assert_eq!(compiled.pass_order(), ["scene", "post", "capture"]);
    assert_eq!(compiled.culled(), ["waste"]);
}

#[test]
fn nothing_is_kept_without_an_output() {
    let mut g = FrameGraph::new();
    let hdr = g.transient("hdr", color(HDR));
    g.pass("scene").color(hdr).add().unwrap();
    let compiled = g.compile(device()).unwrap();
    assert!(compiled.pass_order().is_empty());
    assert_eq!(compiled.culled(), ["scene"]);
}

#[test]
fn reading_a_transient_nobody_writes_is_an_error_naming_both() {
    let mut g = FrameGraph::new();
    let out = g.import("target", color(LDR));
    let ghost = g.transient("ghost", color(HDR));
    g.pass("post").sample(ghost).color(out).add().unwrap();
    g.mark_output(out);
    let message = error(&g, device());
    assert!(
        message.contains("ATL-RENDER-0004")
            && message.contains("post")
            && message.contains("ghost"),
        "{message}"
    );
    // An imported resource already has contents.
    let mut ok = FrameGraph::new();
    let out = ok.import("target", color(LDR));
    let image = ok.import("image", color(LDR));
    ok.pass("post").sample(image).color(out).add().unwrap();
    ok.mark_output(out);
    assert_eq!(names(&ok, device()), ["post"]);
}

#[test]
fn a_cycle_between_passes_is_an_error_naming_them() {
    let mut g = FrameGraph::new();
    let out = g.import("target", color(LDR));
    let x = g.transient("x", color(HDR));
    let y = g.transient("y", color(HDR));
    g.pass("a").sample(x).color(y).add().unwrap();
    g.pass("b").sample(y).color(x).add().unwrap();
    g.pass("end").sample(x).sample(y).color(out).add().unwrap();
    g.mark_output(out);
    let message = error(&g, device());
    assert!(
        message.contains("ATL-RENDER-0005") && message.contains('a') && message.contains('b'),
        "{message}"
    );
}

#[test]
fn a_history_resource_is_read_before_it_is_written() {
    let mut g = FrameGraph::new();
    let out = g.import("target", color(LDR));
    let history = g.import_history("history", color(HDR));
    g.pass("update").color(history).add().unwrap();
    g.pass("resolve").sample(history).color(out).add().unwrap();
    g.mark_output(out);
    assert_eq!(
        names(&g, device()),
        ["resolve", "update"],
        "the reader sees last frame's contents"
    );
}

#[test]
fn a_pass_that_needs_a_missing_capability_is_replaced_by_its_fallback() {
    let mut g = FrameGraph::new();
    let out = g.import("target", color(LDR));
    let ao = g.transient("ao", color(LDR));
    g.pass("ao compute")
        .requires(Capabilities::COMPUTE)
        .color(ao)
        .add()
        .unwrap();
    g.pass("ao cheap")
        .fallback_of("ao compute")
        .color(ao)
        .add()
        .unwrap();
    g.pass("compose").sample(ao).color(out).add().unwrap();
    g.mark_output(out);

    let fast = g.compile(device()).unwrap();
    assert_eq!(fast.pass_order(), ["ao compute", "compose"]);
    assert!(fast.substitutions().is_empty());

    let weak = DeviceCaps::new(Capabilities::NONE, Tier::T4);
    let slow = g.compile(weak).unwrap();
    assert_eq!(slow.pass_order(), ["ao cheap", "compose"]);
    assert_eq!(slow.substitutions(), [("ao compute", "ao cheap")]);
}

#[test]
fn a_tier_below_the_minimum_substitutes_the_same_way() {
    let mut g = FrameGraph::new();
    let out = g.import("target", color(LDR));
    g.pass("clouds volumetric")
        .min_tier(Tier::T3)
        .color(out)
        .add()
        .unwrap();
    g.pass("clouds flat")
        .fallback_of("clouds volumetric")
        .color(out)
        .add()
        .unwrap();
    g.mark_output(out);
    assert_eq!(
        names(&g, DeviceCaps::new(Capabilities::ALL, Tier::T3)),
        ["clouds volumetric"]
    );
    assert_eq!(
        names(&g, DeviceCaps::new(Capabilities::ALL, Tier::T1)),
        ["clouds flat"]
    );
}

#[test]
fn a_needed_pass_without_a_fallback_is_an_error_but_an_unneeded_one_is_just_culled() {
    let weak = DeviceCaps::new(Capabilities::NONE, Tier::T4);
    let mut g = FrameGraph::new();
    let out = g.import("target", color(LDR));
    g.pass("gpu work")
        .requires(Capabilities::COMPUTE)
        .color(out)
        .add()
        .unwrap();
    g.mark_output(out);
    let message = error(&g, weak);
    assert!(
        message.contains("ATL-RENDER-0006")
            && message.contains("gpu work")
            && message.contains("compute"),
        "{message}"
    );

    let mut h = FrameGraph::new();
    let out = h.import("target", color(LDR));
    let scratch = h.transient("scratch", color(LDR));
    h.pass("plain").color(out).add().unwrap();
    h.pass("gpu work")
        .requires(Capabilities::COMPUTE)
        .color(scratch)
        .add()
        .unwrap();
    h.mark_output(out);
    let compiled = h.compile(weak).unwrap();
    assert_eq!(compiled.pass_order(), ["plain"]);
    assert_eq!(compiled.culled(), ["gpu work"]);
}

#[test]
fn a_fallback_must_write_what_the_pass_it_replaces_writes_and_read_nothing_more() {
    let weak = DeviceCaps::new(Capabilities::NONE, Tier::T4);
    let mut g = FrameGraph::new();
    let out = g.import("target", color(LDR));
    let a = g.transient("a", color(LDR));
    let b = g.transient("b", color(LDR));
    g.pass("make a").color(a).add().unwrap();
    g.pass("fancy")
        .requires(Capabilities::COMPUTE)
        .sample(a)
        .color(out)
        .add()
        .unwrap();
    g.pass("plain")
        .fallback_of("fancy")
        .sample(a)
        .sample(b)
        .color(out)
        .add()
        .unwrap();
    g.mark_output(out);
    let message = error(&g, weak);
    assert!(
        message.contains("ATL-RENDER-0007") && message.contains("plain"),
        "{message}"
    );

    let mut h = FrameGraph::new();
    let out = h.import("target", color(LDR));
    let other = h.import("other", color(LDR));
    h.pass("fancy")
        .requires(Capabilities::COMPUTE)
        .color(out)
        .add()
        .unwrap();
    h.pass("plain")
        .fallback_of("fancy")
        .color(other)
        .add()
        .unwrap();
    h.mark_output(out);
    assert!(
        error(&h, weak).contains("ATL-RENDER-0007"),
        "does not write the output of `fancy`"
    );
}

#[test]
fn a_fallback_is_not_part_of_the_graph_unless_it_substitutes() {
    let mut g = FrameGraph::new();
    let out = g.import("target", color(LDR));
    g.pass("main").color(out).add().unwrap();
    g.pass("spare")
        .fallback_of("main")
        .color(out)
        .add()
        .unwrap();
    g.mark_output(out);
    let compiled = g.compile(device()).unwrap();
    assert_eq!(compiled.pass_order(), ["main"]);
    assert!(
        compiled.culled().is_empty(),
        "a spare is not culled, it was never in the graph"
    );
}

#[test]
fn a_fallback_for_an_unknown_pass_and_duplicate_names_are_refused() {
    let mut g = FrameGraph::new();
    let out = g.import("target", color(LDR));
    g.pass("main").color(out).add().unwrap();
    let message = g.pass("main").color(out).add().unwrap_err().to_string();
    assert!(message.contains("ATL-RENDER-0008"), "{message}");
    g.pass("orphan")
        .fallback_of("nothing")
        .color(out)
        .add()
        .unwrap();
    g.mark_output(out);
    assert!(
        error(&g, device()).contains("ATL-RENDER-0007"),
        "no pass `nothing` to replace"
    );
}

#[test]
fn transients_that_are_not_alive_together_share_one_slot() {
    let mut g = FrameGraph::new();
    let out = g.import("target", color(LDR));
    let t1 = g.transient("t1", color(HDR));
    let t2 = g.transient("t2", color(HDR));
    let t3 = g.transient("t3", color(HDR));
    let odd = g.transient("odd", color(LDR));
    g.pass("p1").color(t1).add().unwrap();
    g.pass("p2").sample(t1).color(t2).add().unwrap();
    g.pass("p3").sample(t2).color(t3).add().unwrap();
    g.pass("p4").sample(t3).color(odd).add().unwrap();
    g.pass("p5").sample(odd).color(out).add().unwrap();
    g.mark_output(out);
    let c = g.compile(device()).unwrap();
    assert_eq!(c.lifetime(t1), Some((0, 1)));
    assert_eq!(c.lifetime(t2), Some((1, 2)));
    assert_eq!(c.lifetime(t3), Some((2, 3)));
    assert_eq!(c.slot(t1), c.slot(t3), "t1 is dead before t3 is born");
    assert_ne!(c.slot(t1), c.slot(t2), "t1 and t2 overlap at p2");
    assert_ne!(c.slot(odd), c.slot(t1), "another format never shares");
    assert_eq!(c.slot(out), None, "an imported resource is not pooled");
    assert_eq!(c.slot_count(), 3);
}

#[test]
fn a_transient_only_a_culled_pass_touches_gets_no_slot() {
    let mut g = FrameGraph::new();
    let out = g.import("target", color(LDR));
    let waste = g.transient("waste", color(HDR));
    g.pass("main").color(out).add().unwrap();
    g.pass("waste").color(waste).add().unwrap();
    g.mark_output(out);
    let c = g.compile(device()).unwrap();
    assert_eq!(c.slot(waste), None);
    assert_eq!(c.lifetime(waste), None);
    assert_eq!(c.slot_count(), 0);
}

#[test]
fn passes_with_the_same_attachments_share_one_render_pass() {
    let mut g = FrameGraph::new();
    let out = g.import("target", color(LDR));
    let z = g.transient("depth", depth());
    let hdr = g.transient("hdr", color(HDR));
    g.pass("scene").color(hdr).depth(z).add().unwrap();
    g.pass("lines").color(hdr).depth(z).add().unwrap();
    g.pass("post").sample(hdr).color(out).add().unwrap();
    g.pass("ui").color(out).add().unwrap();
    g.mark_output(out);
    let c = g.compile(device()).unwrap();
    let groups: Vec<Vec<&str>> = c.groups().iter().map(|g| c.group_names(g)).collect();
    assert_eq!(groups, [vec!["scene", "lines"], vec!["post", "ui"]]);
    assert_eq!(c.groups()[0].depth(), Some(z));
    assert_eq!(c.groups()[0].colors(), [hdr]);
}

#[test]
fn a_resolve_target_belongs_to_the_group_and_counts_as_a_write() {
    let mut g = FrameGraph::new();
    let out = g.import("target", color(LDR));
    let msaa = g.transient("msaa", TexDesc::new(LDR, Size::Target, 4));
    g.pass("scene").color(msaa).resolve(out).add().unwrap();
    g.pass("later").sample(out).side_effect().add().unwrap();
    g.mark_output(out);
    let c = g.compile(device()).unwrap();
    assert_eq!(
        c.pass_order(),
        ["scene", "later"],
        "`later` reads what `scene` resolves into"
    );
    assert_eq!(c.groups()[0].resolve(), Some(out));
}

#[test]
fn invalid_resources_are_refused() {
    let mut g = FrameGraph::new();
    let out = g.import("target", color(LDR));
    g.transient("three", TexDesc::new(LDR, Size::Target, 3));
    g.transient("empty", TexDesc::new(LDR, Size::Fixed(0, 4), 1));
    g.pass("main").color(out).add().unwrap();
    g.mark_output(out);
    let message = error(&g, device());
    assert!(message.contains("ATL-RENDER-0009"), "{message}");
}

#[test]
fn the_dump_lists_everything_in_a_stable_text() {
    let mut g = FrameGraph::new();
    let out = g.import("target", color(LDR));
    let hdr = g.transient("hdr", color(HDR));
    let waste = g.transient("waste", color(LDR));
    g.pass("scene").color(hdr).add().unwrap();
    g.pass("post").sample(hdr).color(out).add().unwrap();
    g.pass("waste").color(waste).add().unwrap();
    g.mark_output(out);
    let json = g.compile(device()).unwrap().to_json();
    assert_eq!(
        json,
        concat!(
            "{\"passes\":[",
            "{\"name\":\"scene\",\"order\":0,\"group\":0,\"samples\":[],\"colors\":[\"hdr\"],\"depth\":null,\"resolve\":null},",
            "{\"name\":\"post\",\"order\":1,\"group\":1,\"samples\":[\"hdr\"],\"colors\":[\"target\"],\"depth\":null,\"resolve\":null}],",
            "\"culled\":[\"waste\"],",
            "\"substitutions\":[],",
            "\"resources\":[",
            "{\"name\":\"target\",\"kind\":\"imported\",\"format\":\"Rgba8Unorm\",\"size\":\"target\",\"samples\":1,\"first\":null,\"last\":null,\"slot\":null},",
            "{\"name\":\"hdr\",\"kind\":\"transient\",\"format\":\"Rgba16Float\",\"size\":\"target\",\"samples\":1,\"first\":0,\"last\":1,\"slot\":0},",
            "{\"name\":\"waste\",\"kind\":\"transient\",\"format\":\"Rgba8Unorm\",\"size\":\"target\",\"samples\":1,\"first\":null,\"last\":null,\"slot\":null}],",
            "\"slots\":1}"
        )
    );
    assert_eq!(
        json,
        g.compile(device()).unwrap().to_json(),
        "compiling twice gives the same text"
    );
}

proptest! {
    /// Random graphs declared in a shuffled order: every pass still comes after the passes that
    /// write what it reads, and the same graph always compiles to the same order.
    #[test]
    fn any_declaration_order_gives_a_valid_and_repeatable_order(
        edges in prop::collection::vec((0usize..8, 0usize..8), 0..14),
        shuffle in prop::collection::vec(any::<u32>(), 8),
    ) {
        // Pass i writes resource i; pass j reads resource i for every kept edge i -> j with i < j.
        let mut reads: Vec<Vec<usize>> = vec![Vec::new(); 8];
        for (a, b) in edges {
            if a < b {
                reads[b].push(a);
            }
        }
        let mut declaration: Vec<usize> = (0..8).collect();
        declaration.sort_by_key(|&i| shuffle[i]);
        let build = |declaration: &[usize]| {
            let mut g = FrameGraph::new();
            let ids: Vec<_> = (0..8).map(|i| g.transient(&format!("r{i}"), color(HDR))).collect();
            let out = g.import("target", color(LDR));
            for &i in declaration {
                let mut p = g.pass(&format!("p{i}")).color(ids[i]);
                for &r in &reads[i] {
                    p = p.sample(ids[r]);
                }
                if i == 7 {
                    p = p.side_effect();
                }
                p.add().unwrap();
            }
            g.mark_output(out);
            g
        };
        let g = build(&declaration);
        let compiled = g.compile(device()).unwrap();
        let order: Vec<usize> = compiled
            .pass_order()
            .iter()
            .map(|n| n[1..].parse().unwrap())
            .collect();
        for (at, &pass) in order.iter().enumerate() {
            for &r in &reads[pass] {
                let writer_at = order.iter().position(|&p| p == r);
                prop_assert!(writer_at.is_some_and(|w| w < at), "p{pass} reads r{r}");
            }
        }
        let again = g.compile(device()).unwrap();
        prop_assert_eq!(compiled.pass_order(), again.pass_order());
    }
}

#[test]
fn passes_without_attachments_never_merge_and_differing_depth_or_resolve_splits_a_group() {
    let mut g = FrameGraph::new();
    let out = g.import("target", color(LDR));
    let hdr = g.transient("hdr", color(HDR));
    g.pass("scene").color(hdr).add().unwrap();
    g.pass("capture a").sample(hdr).side_effect().add().unwrap();
    g.pass("capture b").sample(hdr).side_effect().add().unwrap();
    g.pass("post").sample(hdr).color(out).add().unwrap();
    g.mark_output(out);
    let c = g.compile(device()).unwrap();
    let groups: Vec<Vec<&str>> = c.groups().iter().map(|g| c.group_names(g)).collect();
    assert_eq!(
        groups,
        [
            vec!["scene"],
            vec!["capture a"],
            vec!["capture b"],
            vec!["post"]
        ]
    );

    let mut h = FrameGraph::new();
    let out = h.import("target", color(LDR));
    let z1 = h.transient("z1", depth());
    let z2 = h.transient("z2", depth());
    let msaa = h.transient("msaa", TexDesc::new(LDR, Size::Target, 4));
    h.pass("a").color(out).depth(z1).add().unwrap();
    h.pass("b").color(out).depth(z2).add().unwrap();
    h.pass("c").color(msaa).resolve(out).add().unwrap();
    h.pass("d").color(msaa).side_effect().add().unwrap();
    h.mark_output(out);
    let c = h.compile(device()).unwrap();
    let groups: Vec<Vec<&str>> = c.groups().iter().map(|g| c.group_names(g)).collect();
    assert_eq!(groups, [vec!["a"], vec!["b"], vec!["c"], vec!["d"]]);
}

#[test]
fn the_first_usable_fallback_is_chosen_and_all_unusable_ones_leave_the_error() {
    let weak = DeviceCaps::new(Capabilities::NONE, Tier::T4);
    let mut g = FrameGraph::new();
    let out = g.import("target", color(LDR));
    g.pass("best")
        .requires(Capabilities::COMPUTE)
        .color(out)
        .add()
        .unwrap();
    g.pass("good")
        .fallback_of("best")
        .requires(Capabilities::COMPUTE)
        .color(out)
        .add()
        .unwrap();
    g.pass("plain")
        .fallback_of("best")
        .color(out)
        .add()
        .unwrap();
    g.mark_output(out);
    let c = g.compile(weak).unwrap();
    assert_eq!(c.pass_order(), ["plain"], "`good` needs compute too");
    assert_eq!(c.substitutions(), [("best", "plain")]);

    let mut h = FrameGraph::new();
    let out = h.import("target", color(LDR));
    h.pass("best")
        .requires(Capabilities::COMPUTE)
        .color(out)
        .add()
        .unwrap();
    h.pass("good")
        .fallback_of("best")
        .requires(Capabilities::COMPUTE)
        .color(out)
        .add()
        .unwrap();
    h.mark_output(out);
    let message = error(&h, weak);
    assert!(
        message.contains("ATL-RENDER-0006") && message.contains("best"),
        "{message}"
    );
}
