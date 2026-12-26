use crate::common::events;
use crate::common::events_with_diagnostics;
use indoc::formatdoc;
use indoc::indoc;

fn assert_events(input: &str, expected: &[&str]) {
    let mut lines = vec!["+STR"];
    lines.extend_from_slice(expected);
    lines.push("-STR");
    similar_asserts::assert_eq!(actual: events(input), expected: lines.join("\n"), "input: {input:?}");
}

fn assert_events_that_github_rejects(input: &str, expected_codes: &[&str], expected: &[&str]) {
    let (rendered, codes) = events_with_diagnostics(input);
    similar_asserts::assert_eq!(actual: codes, expected: expected_codes, "input: {input:?}\n{rendered}");
    let mut lines = vec!["+STR"];
    lines.extend_from_slice(expected);
    lines.push("-STR");
    similar_asserts::assert_eq!(actual: rendered, expected: lines.join("\n"), "input: {input:?}");
}

#[test]
fn example_2_1_sequence_of_scalars() {
    assert_events(
        indoc! {r#"
            - Mark McGwire
            - Sammy Sosa
            - Ken Griffey"#},
        &[
            "+DOC",
            "+SEQ",
            "=VAL :Mark McGwire",
            "=VAL :Sammy Sosa",
            "=VAL :Ken Griffey",
            "-SEQ",
            "-DOC",
        ],
    );
}

#[test]
fn example_2_2_mapping_scalars_to_scalars() {
    assert_events(
        indoc! {r#"
            hr:  65    # Home runs
            avg: 0.278 # Batting average
            rbi: 147   # Runs Batted In"#},
        &[
            "+DOC",
            "+MAP",
            "=VAL :hr",
            "=VAL :65",
            "=VAL :avg",
            "=VAL :0.278",
            "=VAL :rbi",
            "=VAL :147",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_2_3_mapping_scalars_to_sequences() {
    assert_events(
        indoc! {r#"
            american:
            - Boston Red Sox
            - Detroit Tigers
            - New York Yankees
            national:
            - New York Mets
            - Chicago Cubs
            - Atlanta Braves"#},
        &[
            "+DOC",
            "+MAP",
            "=VAL :american",
            "+SEQ",
            "=VAL :Boston Red Sox",
            "=VAL :Detroit Tigers",
            "=VAL :New York Yankees",
            "-SEQ",
            "=VAL :national",
            "+SEQ",
            "=VAL :New York Mets",
            "=VAL :Chicago Cubs",
            "=VAL :Atlanta Braves",
            "-SEQ",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_2_4_sequence_of_mappings() {
    assert_events(
        indoc! {r#"
            -
              name: Mark McGwire
              hr:   65
              avg:  0.278
            -
              name: Sammy Sosa
              hr:   63
              avg:  0.288"#},
        &[
            "+DOC",
            "+SEQ",
            "+MAP",
            "=VAL :name",
            "=VAL :Mark McGwire",
            "=VAL :hr",
            "=VAL :65",
            "=VAL :avg",
            "=VAL :0.278",
            "-MAP",
            "+MAP",
            "=VAL :name",
            "=VAL :Sammy Sosa",
            "=VAL :hr",
            "=VAL :63",
            "=VAL :avg",
            "=VAL :0.288",
            "-MAP",
            "-SEQ",
            "-DOC",
        ],
    );
}

#[test]
fn example_2_5_sequence_of_sequences() {
    assert_events(
        indoc! {r#"
            - [name        , hr, avg  ]
            - [Mark McGwire, 65, 0.278]
            - [Sammy Sosa  , 63, 0.288]"#},
        &[
            "+DOC",
            "+SEQ",
            "+SEQ []",
            "=VAL :name",
            "=VAL :hr",
            "=VAL :avg",
            "-SEQ",
            "+SEQ []",
            "=VAL :Mark McGwire",
            "=VAL :65",
            "=VAL :0.278",
            "-SEQ",
            "+SEQ []",
            "=VAL :Sammy Sosa",
            "=VAL :63",
            "=VAL :0.288",
            "-SEQ",
            "-SEQ",
            "-DOC",
        ],
    );
}

#[test]
fn example_2_6_mapping_of_mappings() {
    assert_events(
        indoc! {r#"
            Mark McGwire: {hr: 65, avg: 0.278}
            Sammy Sosa: {
                hr: 63,
                avg: 0.288
              }"#},
        &[
            "+DOC",
            "+MAP",
            "=VAL :Mark McGwire",
            "+MAP {}",
            "=VAL :hr",
            "=VAL :65",
            "=VAL :avg",
            "=VAL :0.278",
            "-MAP",
            "=VAL :Sammy Sosa",
            "+MAP {}",
            "=VAL :hr",
            "=VAL :63",
            "=VAL :avg",
            "=VAL :0.288",
            "-MAP",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_2_7_two_documents_in_a_stream() {
    assert_events(
        indoc! {r#"
            # Ranking of 1998 home runs
            ---
            - Mark McGwire
            - Sammy Sosa
            - Ken Griffey

            # Team ranking
            ---
            - Chicago Cubs
            - St Louis Cardinals"#},
        &[
            "+DOC ---",
            "+SEQ",
            "=VAL :Mark McGwire",
            "=VAL :Sammy Sosa",
            "=VAL :Ken Griffey",
            "-SEQ",
            "-DOC",
            "+DOC ---",
            "+SEQ",
            "=VAL :Chicago Cubs",
            "=VAL :St Louis Cardinals",
            "-SEQ",
            "-DOC",
        ],
    );
}

#[test]
fn example_2_8_play_by_play_feed() {
    assert_events(
        indoc! {r#"
            ---
            time: 20:03:20
            player: Sammy Sosa
            action: strike (miss)
            ...
            ---
            time: 20:03:47
            player: Sammy Sosa
            action: grand slam
            ..."#},
        &[
            "+DOC ---",
            "+MAP",
            "=VAL :time",
            "=VAL :20:03:20",
            "=VAL :player",
            "=VAL :Sammy Sosa",
            "=VAL :action",
            "=VAL :strike (miss)",
            "-MAP",
            "-DOC ...",
            "+DOC ---",
            "+MAP",
            "=VAL :time",
            "=VAL :20:03:47",
            "=VAL :player",
            "=VAL :Sammy Sosa",
            "=VAL :action",
            "=VAL :grand slam",
            "-MAP",
            "-DOC ...",
        ],
    );
}

#[test]
fn example_2_10_anchor_and_alias() {
    assert_events(
        indoc! {r#"
            ---
            hr:
              - Mark McGwire
              # Following node labeled SS
              - &SS Sammy Sosa
            rbi:
              - *SS # Subsequent occurrence
              - Ken Griffey"#},
        &[
            "+DOC ---",
            "+MAP",
            "=VAL :hr",
            "+SEQ",
            "=VAL :Mark McGwire",
            "=VAL &SS :Sammy Sosa",
            "-SEQ",
            "=VAL :rbi",
            "+SEQ",
            "=ALI *SS",
            "=VAL :Ken Griffey",
            "-SEQ",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_2_11_mapping_between_sequences() {
    assert_events(
        indoc! {r#"
            ? - Detroit Tigers
              - Chicago cubs
            :
              - 2001-07-23

            ? [ New York Yankees,
                Atlanta Braves ]
            : [ 2001-07-02, 2001-08-12,
                2001-08-14 ]"#},
        &[
            "+DOC",
            "+MAP",
            "+SEQ",
            "=VAL :Detroit Tigers",
            "=VAL :Chicago cubs",
            "-SEQ",
            "+SEQ",
            "=VAL :2001-07-23",
            "-SEQ",
            "+SEQ []",
            "=VAL :New York Yankees",
            "=VAL :Atlanta Braves",
            "-SEQ",
            "+SEQ []",
            "=VAL :2001-07-02",
            "=VAL :2001-08-12",
            "=VAL :2001-08-14",
            "-SEQ",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_2_12_compact_nested_mapping() {
    assert_events(
        indoc! {r#"
            ---
            # Products purchased
            - item    : Super Hoop
              quantity: 1
            - item    : Basketball
              quantity: 4
            - item    : Big Shoes
              quantity: 1"#},
        &[
            "+DOC ---",
            "+SEQ",
            "+MAP",
            "=VAL :item",
            "=VAL :Super Hoop",
            "=VAL :quantity",
            "=VAL :1",
            "-MAP",
            "+MAP",
            "=VAL :item",
            "=VAL :Basketball",
            "=VAL :quantity",
            "=VAL :4",
            "-MAP",
            "+MAP",
            "=VAL :item",
            "=VAL :Big Shoes",
            "=VAL :quantity",
            "=VAL :1",
            "-MAP",
            "-SEQ",
            "-DOC",
        ],
    );
}

#[test]
fn example_2_13_literal_newlines_are_preserved() {
    assert_events(
        indoc! {r#"
            # ASCII Art
            --- |
              \//||\/||
              // ||  ||__"#},
        &["+DOC ---", r"=VAL |\\//||\\/||\n// ||  ||__", "-DOC"],
    );
}

#[test]
fn example_2_14_folded_newlines_become_spaces() {
    assert_events(
        indoc! {r#"
            --- >
              Mark McGwire's
              year was crippled
              by a knee injury."#},
        &[
            "+DOC ---",
            "=VAL >Mark McGwire's year was crippled by a knee injury.",
            "-DOC",
        ],
    );
}

#[test]
fn example_2_15_folded_more_indented_lines_keep_their_breaks() {
    assert_events(
        concat!(
            ">\n",
            " Sammy Sosa completed another\n",
            " fine season with great stats.\n",
            " \n",
            "   63 Home Runs\n",
            "   0.288 Batting Average\n",
            " \n",
            " What a year!",
        ),
        &[
            "+DOC",
            r"=VAL >Sammy Sosa completed another fine season with great stats.\n\n  63 Home Runs\n  0.288 Batting Average\n\nWhat a year!",
            "-DOC",
        ],
    );
}

#[test]
fn example_2_16_indentation_determines_scope() {
    assert_events(
        indoc! {r#"
            name: Mark McGwire
            accomplishment: >
              Mark set a major league
              home run record in 1998.
            stats: |
              65 Home Runs
              0.278 Batting Average
        "#},
        &[
            "+DOC",
            "+MAP",
            "=VAL :name",
            "=VAL :Mark McGwire",
            "=VAL :accomplishment",
            r"=VAL >Mark set a major league home run record in 1998.\n",
            "=VAL :stats",
            r"=VAL |65 Home Runs\n0.278 Batting Average\n",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_2_17_quoted_scalars() {
    assert_events(
        indoc! {r#"
            unicode: "Sosa did fine.\u263A"
            control: "\b1998\t1999\t2000\n"
            hex esc: "\x0d\x0a is \r\n"

            single: '"Howdy!" he cried.'
            quoted: ' # Not a ''comment''.'
            tie-fighter: '|\-*-/|'"#},
        &[
            "+DOC",
            "+MAP",
            "=VAL :unicode",
            "=VAL \"Sosa did fine.\u{263A}",
            "=VAL :control",
            r#"=VAL "\b1998\t1999\t2000\n"#,
            "=VAL :hex esc",
            r#"=VAL "\r\n is \r\n"#,
            "=VAL :single",
            "=VAL '\"Howdy!\" he cried.",
            "=VAL :quoted",
            "=VAL ' # Not a 'comment'.",
            "=VAL :tie-fighter",
            r"=VAL '|\\-*-/|",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_2_18_multi_line_flow_scalars() {
    assert_events(
        indoc! {r#"
            plain:
              This unquoted scalar
              spans many lines.

            quoted: "So does this
              quoted scalar.\n""#},
        &[
            "+DOC",
            "+MAP",
            "=VAL :plain",
            "=VAL :This unquoted scalar spans many lines.",
            "=VAL :quoted",
            r#"=VAL "So does this quoted scalar.\n"#,
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_2_23_various_explicit_tags() {
    assert_events(
        indoc! {r#"
            ---
            not-date: !!str 2002-04-28

            picture: !!binary |
             R0lGODlhDAAMAIQAAP//9/X
             17unp5WZmZgAAAOfn515eXv
             Pz7Y6OjuDg4J+fn5OTk6enp
             56enmleECcgggoBADs=

            application specific tag: !something |
             The semantics of the tag
             above may be different for
             different documents."#},
        &[
            "+DOC ---",
            "+MAP",
            "=VAL :not-date",
            "=VAL <tag:yaml.org,2002:str> :2002-04-28",
            "=VAL :picture",
            r"=VAL <tag:yaml.org,2002:binary> |R0lGODlhDAAMAIQAAP//9/X\n17unp5WZmZgAAAOfn515eXv\nPz7Y6OjuDg4J+fn5OTk6enp\n56enmleECcgggoBADs=\n",
            "=VAL :application specific tag",
            r"=VAL <!something> |The semantics of the tag\nabove may be different for\ndifferent documents.",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_2_24_global_tags() {
    assert_events(
        indoc! {r#"
            %TAG ! tag:clarkevans.com,2002:
            --- !shape
              # Use the ! handle for presenting
              # tag:clarkevans.com,2002:circle
            - !circle
              center: &ORIGIN {x: 73, y: 129}
              radius: 7
            - !line
              start: *ORIGIN
              finish: { x: 89, y: 102 }
            - !label
              start: *ORIGIN
              color: 0xFFEEBB
              text: Pretty vector drawing."#},
        &[
            "+DOC ---",
            "+SEQ <tag:clarkevans.com,2002:shape>",
            "+MAP <tag:clarkevans.com,2002:circle>",
            "=VAL :center",
            "+MAP {} &ORIGIN",
            "=VAL :x",
            "=VAL :73",
            "=VAL :y",
            "=VAL :129",
            "-MAP",
            "=VAL :radius",
            "=VAL :7",
            "-MAP",
            "+MAP <tag:clarkevans.com,2002:line>",
            "=VAL :start",
            "=ALI *ORIGIN",
            "=VAL :finish",
            "+MAP {}",
            "=VAL :x",
            "=VAL :89",
            "=VAL :y",
            "=VAL :102",
            "-MAP",
            "-MAP",
            "+MAP <tag:clarkevans.com,2002:label>",
            "=VAL :start",
            "=ALI *ORIGIN",
            "=VAL :color",
            "=VAL :0xFFEEBB",
            "=VAL :text",
            "=VAL :Pretty vector drawing.",
            "-MAP",
            "-SEQ",
            "-DOC",
        ],
    );
}

#[test]
fn example_2_25_unordered_sets() {
    assert_events(
        indoc! {r#"
            # Sets are represented as a
            # Mapping where each key is
            # associated with a null value
            --- !!set
            ? Mark McGwire
            ? Sammy Sosa
            ? Ken Griffey"#},
        &[
            "+DOC ---",
            "+MAP <tag:yaml.org,2002:set>",
            "=VAL :Mark McGwire",
            "=VAL :",
            "=VAL :Sammy Sosa",
            "=VAL :",
            "=VAL :Ken Griffey",
            "=VAL :",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_2_26_ordered_mappings() {
    assert_events(
        indoc! {r#"
            # Ordered maps are represented as
            # A sequence of mappings, with
            # each mapping having one key
            --- !!omap
            - Mark McGwire: 65
            - Sammy Sosa: 63
            - Ken Griffey: 58"#},
        &[
            "+DOC ---",
            "+SEQ <tag:yaml.org,2002:omap>",
            "+MAP",
            "=VAL :Mark McGwire",
            "=VAL :65",
            "-MAP",
            "+MAP",
            "=VAL :Sammy Sosa",
            "=VAL :63",
            "-MAP",
            "+MAP",
            "=VAL :Ken Griffey",
            "=VAL :58",
            "-MAP",
            "-SEQ",
            "-DOC",
        ],
    );
}

#[test]
fn example_2_27_invoice() {
    assert_events(
        indoc! {r#"
            --- !<tag:clarkevans.com,2002:invoice>
            invoice: 34843
            date   : 2001-01-23
            bill-to: &id001
                given  : Chris
                family : Dumars
                address:
                    lines: |
                        458 Walkman Dr.
                        Suite #292
                    city    : Royal Oak
                    state   : MI
                    postal  : 48046
            ship-to: *id001
            product:
                - sku         : BL394D
                  quantity    : 4
                  description : Basketball
                  price       : 450.00
                - sku         : BL4438H
                  quantity    : 1
                  description : Super Hoop
                  price       : 2392.00
            tax  : 251.42
            total: 4443.52
            comments:
                Late afternoon is best.
                Backup contact is Nancy
                Billsmer @ 338-4338."#},
        &[
            "+DOC ---",
            "+MAP <tag:clarkevans.com,2002:invoice>",
            "=VAL :invoice",
            "=VAL :34843",
            "=VAL :date",
            "=VAL :2001-01-23",
            "=VAL :bill-to",
            "+MAP &id001",
            "=VAL :given",
            "=VAL :Chris",
            "=VAL :family",
            "=VAL :Dumars",
            "=VAL :address",
            "+MAP",
            "=VAL :lines",
            r"=VAL |458 Walkman Dr.\nSuite #292\n",
            "=VAL :city",
            "=VAL :Royal Oak",
            "=VAL :state",
            "=VAL :MI",
            "=VAL :postal",
            "=VAL :48046",
            "-MAP",
            "-MAP",
            "=VAL :ship-to",
            "=ALI *id001",
            "=VAL :product",
            "+SEQ",
            "+MAP",
            "=VAL :sku",
            "=VAL :BL394D",
            "=VAL :quantity",
            "=VAL :4",
            "=VAL :description",
            "=VAL :Basketball",
            "=VAL :price",
            "=VAL :450.00",
            "-MAP",
            "+MAP",
            "=VAL :sku",
            "=VAL :BL4438H",
            "=VAL :quantity",
            "=VAL :1",
            "=VAL :description",
            "=VAL :Super Hoop",
            "=VAL :price",
            "=VAL :2392.00",
            "-MAP",
            "-SEQ",
            "=VAL :tax",
            "=VAL :251.42",
            "=VAL :total",
            "=VAL :4443.52",
            "=VAL :comments",
            "=VAL :Late afternoon is best. Backup contact is Nancy Billsmer @ 338-4338.",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_2_28_log_file() {
    assert_events(
        indoc! {r#"
            ---
            Time: 2001-11-23 15:01:42 -5
            User: ed
            Warning:
              This is an error message
              for the log file
            ---
            Time: 2001-11-23 15:02:31 -5
            User: ed
            Warning:
              A slightly different error
              message.
            ---
            Date: 2001-11-23 15:03:17 -5
            User: ed
            Fatal:
              Unknown variable "bar"
            Stack:
              - file: TopClass.py
                line: 23
                code: |
                  x = MoreObject("345\n")
              - file: MoreClass.py
                line: 58
                code: |-
                  foo = bar"#},
        &[
            "+DOC ---",
            "+MAP",
            "=VAL :Time",
            "=VAL :2001-11-23 15:01:42 -5",
            "=VAL :User",
            "=VAL :ed",
            "=VAL :Warning",
            "=VAL :This is an error message for the log file",
            "-MAP",
            "-DOC",
            "+DOC ---",
            "+MAP",
            "=VAL :Time",
            "=VAL :2001-11-23 15:02:31 -5",
            "=VAL :User",
            "=VAL :ed",
            "=VAL :Warning",
            "=VAL :A slightly different error message.",
            "-MAP",
            "-DOC",
            "+DOC ---",
            "+MAP",
            "=VAL :Date",
            "=VAL :2001-11-23 15:03:17 -5",
            "=VAL :User",
            "=VAL :ed",
            "=VAL :Fatal",
            "=VAL :Unknown variable \"bar\"",
            "=VAL :Stack",
            "+SEQ",
            "+MAP",
            "=VAL :file",
            "=VAL :TopClass.py",
            "=VAL :line",
            "=VAL :23",
            "=VAL :code",
            r#"=VAL |x = MoreObject("345\\n")\n"#,
            "-MAP",
            "+MAP",
            "=VAL :file",
            "=VAL :MoreClass.py",
            "=VAL :line",
            "=VAL :58",
            "=VAL :code",
            "=VAL |foo = bar",
            "-MAP",
            "-SEQ",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_5_3_block_structure_indicators() {
    assert_events(
        indoc! {r#"
            sequence:
            - one
            - two
            mapping:
              ? sky
              : blue
              sea : green"#},
        &[
            "+DOC",
            "+MAP",
            "=VAL :sequence",
            "+SEQ",
            "=VAL :one",
            "=VAL :two",
            "-SEQ",
            "=VAL :mapping",
            "+MAP",
            "=VAL :sky",
            "=VAL :blue",
            "=VAL :sea",
            "=VAL :green",
            "-MAP",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_5_4_flow_collection_indicators() {
    assert_events(
        indoc! {r#"
            sequence: [ one, two, ]
            mapping: { sky: blue, sea: green }"#},
        &[
            "+DOC",
            "+MAP",
            "=VAL :sequence",
            "+SEQ []",
            "=VAL :one",
            "=VAL :two",
            "-SEQ",
            "=VAL :mapping",
            "+MAP {}",
            "=VAL :sky",
            "=VAL :blue",
            "=VAL :sea",
            "=VAL :green",
            "-MAP",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_5_5_comment_only_stream_has_no_documents() {
    assert_events("# Comment only.", &[]);
}

#[test]
fn example_5_6_node_property_indicators() {
    assert_events(
        indoc! {r#"
            anchored: !local &anchor value
            alias: *anchor"#},
        &[
            "+DOC",
            "+MAP",
            "=VAL :anchored",
            "=VAL &anchor <!local> :value",
            "=VAL :alias",
            "=ALI *anchor",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_5_7_block_scalar_indicators() {
    assert_events(
        indoc! {r#"
            literal: |
              some
              text
            folded: >
              some
              text
        "#},
        &[
            "+DOC",
            "+MAP",
            "=VAL :literal",
            r"=VAL |some\ntext\n",
            "=VAL :folded",
            r"=VAL >some text\n",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_5_8_quoted_scalar_indicators() {
    assert_events(
        indoc! {r#"
            single: 'text'
            double: "text""#},
        &[
            "+DOC",
            "+MAP",
            "=VAL :single",
            "=VAL 'text",
            "=VAL :double",
            "=VAL \"text",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_5_12_tabs_and_spaces() {
    assert_events(
        concat!(
            "# Tabs and spaces\n",
            "quoted: \"Quoted \t\"\n",
            "block:\t|\n",
            "  void main() {\n",
            "  \tprintf(\"Hello, world!\\n\");\n",
            "  }",
        ),
        &[
            "+DOC",
            "+MAP",
            "=VAL :quoted",
            r#"=VAL "Quoted \t"#,
            "=VAL :block",
            r#"=VAL |void main() {\n\tprintf("Hello, world!\\n");\n}"#,
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_5_13_escaped_characters() {
    let (_, stream, diagnostics) = crate::common::parse(indoc! {r#"
    "Fun with \\
    \" \a \b \e \f \
    \n \r \t \v \0 \
    \  \_ \N \L \P \
    \x41 \u0041 \U00000041""#});
    similar_asserts::assert_eq!(
        actual: crate::common::codes(&diagnostics),
        expected: Vec::<String>::new()
    );
    similar_asserts::assert_eq!(
        actual: stream.documents[0].root.as_scalar().unwrap().value,
        expected: concat!(
            "Fun with \\ \" \u{7} \u{8} \u{1b} \u{c} \n",
            " \r \t \u{b} \0 \u{20} \u{a0} \u{85} \u{2028} \u{2029} A A A",
        )
    );
}

#[test]
fn example_5_14_invalid_escaped_characters() {
    let (_, diagnostics) = events_with_diagnostics(indoc! {r#"
        Bad escapes:
          "\c
          \xq-""#});
    similar_asserts::assert_eq!(actual: diagnostics, expected: ["invalid-escape", "invalid-escape"]);
}

#[test]
fn example_6_1_indentation_spaces() {
    assert_events(
        concat!(
            "  # Leading comment line spaces are\n",
            "   # neither content nor indentation.\n",
            "    \n",
            "Not indented:\n",
            " By one space: |\n",
            "    By four\n",
            "      spaces\n",
            " Flow style: [    # Leading spaces\n",
            "   By two,        # in flow style\n",
            "  Also by two,    # are neither\n",
            "  \tStill by two   # content nor\n",
            "    ]             # indentation.",
        ),
        &[
            "+DOC",
            "+MAP",
            "=VAL :Not indented",
            "+MAP",
            "=VAL :By one space",
            r"=VAL |By four\n  spaces\n",
            "=VAL :Flow style",
            "+SEQ []",
            "=VAL :By two",
            "=VAL :Also by two",
            "=VAL :Still by two",
            "-SEQ",
            "-MAP",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_6_2_indentation_indicators() {
    assert_events_that_github_rejects(
        concat!("? a\n", ": -\tb\n", "  -  -\tc\n", "     - d",),
        &["tab-in-indentation", "tab-in-indentation"],
        &[
            "+DOC", "+MAP", "=VAL :a", "+SEQ", "=VAL :b", "+SEQ", "=VAL :c", "=VAL :d", "-SEQ",
            "-SEQ", "-MAP", "-DOC",
        ],
    );
}

#[test]
fn example_6_3_separation_spaces() {
    assert_events_that_github_rejects(
        concat!("- foo:\t bar\n", "- - baz\n", "  -\tbaz",),
        &["tab-in-indentation"],
        &[
            "+DOC",
            "+SEQ",
            "+MAP",
            "=VAL :foo",
            "=VAL :bar",
            "-MAP",
            "+SEQ",
            "=VAL :baz",
            "=VAL :baz",
            "-SEQ",
            "-SEQ",
            "-DOC",
        ],
    );
}

#[test]
fn example_6_4_line_prefixes() {
    assert_events(
        concat!(
            "plain: text\n",
            "  lines\n",
            "quoted: \"text\n",
            "  \tlines\"\n",
            "block: |\n",
            "  text\n",
            "   \tlines\n",
        ),
        &[
            "+DOC",
            "+MAP",
            "=VAL :plain",
            "=VAL :text lines",
            "=VAL :quoted",
            "=VAL \"text lines",
            "=VAL :block",
            r"=VAL |text\n \tlines\n",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_6_5_empty_lines() {
    assert_events(
        concat!(
            "Folding:\n",
            "  \"Empty line\n",
            "   \t\n",
            "  as a line feed\"\n",
            "Chomping: |\n",
            "  Clipped empty lines\n",
            " ",
        ),
        &[
            "+DOC",
            "+MAP",
            "=VAL :Folding",
            r#"=VAL "Empty line\nas a line feed"#,
            "=VAL :Chomping",
            r"=VAL |Clipped empty lines\n",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_6_6_line_folding() {
    assert_events(
        concat!(
            ">-\n",
            "  trimmed\n",
            "  \n",
            " \n",
            "\n",
            "  as\n",
            "  space",
        ),
        &["+DOC", r"=VAL >trimmed\n\n\nas space", "-DOC"],
    );
}

#[test]
fn example_6_7_block_folding() {
    assert_events(
        concat!(">\n", "  foo \n", " \n", "  \t bar\n", "\n", "  baz\n",),
        &["+DOC", r"=VAL >foo \n\n\t bar\n\nbaz\n", "-DOC"],
    );
}

#[test]
fn example_6_8_flow_folding() {
    assert_events(
        concat!(
            "\"\n",
            "  foo \n",
            " \n",
            "  \t bar\n",
            "\n",
            "  baz\n",
            "\"",
        ),
        &["+DOC", r#"=VAL " foo\nbar\nbaz "#, "-DOC"],
    );
}

#[test]
fn example_6_9_and_6_11_separated_comments() {
    let expected = ["+DOC", "+MAP", "=VAL :key", "=VAL :value", "-MAP", "-DOC"];
    assert_events(
        indoc! {r#"
        key:    # Comment
          value"#},
        &expected,
    );
    assert_events(
        indoc! {r#"
        key:    # Comment
                # lines
          value

    "#},
        &expected,
    );
}

#[test]
fn example_6_12_separation_spaces_in_a_flow_key() {
    assert_events(
        indoc! {r#"
            { first: Sammy, last: Sosa }:
            # Statistics:
              hr:  # Home runs
                 65
              avg: # Average
               0.278"#},
        &[
            "+DOC",
            "+MAP",
            "+MAP {}",
            "=VAL :first",
            "=VAL :Sammy",
            "=VAL :last",
            "=VAL :Sosa",
            "-MAP",
            "+MAP",
            "=VAL :hr",
            "=VAL :65",
            "=VAL :avg",
            "=VAL :0.278",
            "-MAP",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_6_13_and_6_14_reserved_and_newer_directives() {
    assert_events_that_github_rejects(
        indoc! {r#"
            %FOO  bar baz # Should be ignored
                           # with a warning.
            --- "foo""#},
        &["unknown-directive"],
        &["+DOC ---", "=VAL \"foo", "-DOC"],
    );
    assert_events_that_github_rejects(
        indoc! {r#"
            %YAML 1.3 # Attempt parsing
                       # with a warning
            ---
            "foo""#},
        &["unsupported-yaml-version"],
        &["+DOC ---", "=VAL \"foo", "-DOC"],
    );
}

#[test]
fn example_6_16_and_6_20_tag_handles() {
    assert_events(
        indoc! {r#"
            %TAG !yaml! tag:yaml.org,2002:
            ---
            !yaml!str "foo""#},
        &["+DOC ---", "=VAL <tag:yaml.org,2002:str> \"foo", "-DOC"],
    );
    assert_events(
        indoc! {r#"
            %TAG !e! tag:example.com,2000:app/
            ---
            !e!foo "bar""#},
        &[
            "+DOC ---",
            "=VAL <tag:example.com,2000:app/foo> \"bar",
            "-DOC",
        ],
    );
}

#[test]
fn example_6_18_primary_tag_handle_per_document() {
    assert_events(
        indoc! {r#"
            # Private
            !foo "bar"
            ...
            # Global
            %TAG ! tag:example.com,2000:app/
            ---
            !foo "bar""#},
        &[
            "+DOC",
            "=VAL <!foo> \"bar",
            "-DOC ...",
            "+DOC ---",
            "=VAL <tag:example.com,2000:app/foo> \"bar",
            "-DOC",
        ],
    );
}

#[test]
fn example_6_19_secondary_tag_handle() {
    assert_events(
        indoc! {r#"
            %TAG !! tag:example.com,2000:app/
            ---
            !!int 1 - 3 # Interval, not integer"#},
        &[
            "+DOC ---",
            "=VAL <tag:example.com,2000:app/int> :1 - 3",
            "-DOC",
        ],
    );
}

#[test]
fn example_6_21_local_tag_prefix() {
    assert_events(
        indoc! {r#"
            %TAG !m! !my-
            --- # Bulb here
            !m!light fluorescent
            ...
            %TAG !m! !my-
            --- # Color here
            !m!light green"#},
        &[
            "+DOC ---",
            "=VAL <!my-light> :fluorescent",
            "-DOC ...",
            "+DOC ---",
            "=VAL <!my-light> :green",
            "-DOC",
        ],
    );
}

#[test]
fn example_6_23_node_properties() {
    assert_events(
        indoc! {r#"
            !!str &a1 "foo":
              !!str bar
            &a2 baz : *a1"#},
        &[
            "+DOC",
            "+MAP",
            "=VAL &a1 <tag:yaml.org,2002:str> \"foo",
            "=VAL <tag:yaml.org,2002:str> :bar",
            "=VAL &a2 :baz",
            "=ALI *a1",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_6_24_verbatim_tags() {
    assert_events(
        indoc! {r#"
            !<tag:yaml.org,2002:str> foo :
              !<!bar> baz"#},
        &[
            "+DOC",
            "+MAP",
            "=VAL <tag:yaml.org,2002:str> :foo",
            "=VAL <!bar> :baz",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_6_26_tag_shorthands() {
    assert_events(
        indoc! {r#"
            %TAG !e! tag:example.com,2000:app/
            ---
            - !local foo
            - !!str bar
            - !e!tag%21 baz
        "#},
        &[
            "+DOC ---",
            "+SEQ",
            "=VAL <!local> :foo",
            "=VAL <tag:yaml.org,2002:str> :bar",
            "=VAL <tag:example.com,2000:app/tag%21> :baz",
            "-SEQ",
            "-DOC",
        ],
    );
}

#[test]
fn example_6_28_non_specific_tags() {
    assert_events(
        indoc! {r#"
            # Assuming conventional resolution:
            - "12"
            - 12
            - ! 12"#},
        &[
            "+DOC",
            "+SEQ",
            "=VAL \"12",
            "=VAL :12",
            "=VAL <!> :12",
            "-SEQ",
            "-DOC",
        ],
    );
}

#[test]
fn example_7_1_alias_nodes() {
    assert_events(
        indoc! {r#"
            First occurrence: &anchor Foo
            Second occurrence: *anchor
            Override anchor: &anchor Bar
            Reuse anchor: *anchor"#},
        &[
            "+DOC",
            "+MAP",
            "=VAL :First occurrence",
            "=VAL &anchor :Foo",
            "=VAL :Second occurrence",
            "=ALI *anchor",
            "=VAL :Override anchor",
            "=VAL &anchor :Bar",
            "=VAL :Reuse anchor",
            "=ALI *anchor",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_7_2_empty_content() {
    assert_events_that_github_rejects(
        indoc! {r#"
            {
              foo : !!str,
              !!str : bar,
            }"#},
        &["duplicate-node-property", "missing-flow-entry-separator"],
        &[
            "+DOC",
            "+MAP {}",
            "=VAL :foo",
            "=VAL <tag:yaml.org,2002:str,> :",
            "=VAL :",
            "=VAL :bar",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_7_3_completely_empty_flow_nodes() {
    assert_events_that_github_rejects(
        indoc! {r#"
            {
              ? foo :,
              : bar,
            }
        "#},
        &["value-indicator-without-key"],
        &[
            "+DOC",
            "+MAP {}",
            "=VAL :foo",
            "=VAL :",
            "=VAL :",
            "=VAL :bar",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_7_4_and_7_8_implicit_keys_of_quoted_scalars() {
    for quote in ['"', '\''] {
        let input = formatdoc!(
            r#"
                {quote}implicit block key{quote} : [
                  {quote}implicit flow key{quote} : value,
                 ]"#
        );
        let block_key = format!("=VAL {quote}implicit block key");
        let flow_key = format!("=VAL {quote}implicit flow key");
        assert_events(
            &input,
            &[
                "+DOC",
                "+MAP",
                &block_key,
                "+SEQ []",
                "+MAP {}",
                &flow_key,
                "=VAL :value",
                "-MAP",
                "-SEQ",
                "-MAP",
                "-DOC",
            ],
        );
    }
}

#[test]
fn example_7_5_double_quoted_line_breaks() {
    assert_events(
        concat!(
            "\"folded \n",
            "to a space,\t\n",
            " \n",
            "to a line feed, or \t\\\n",
            " \\ \tnon-content\"",
        ),
        &[
            "+DOC",
            r#"=VAL "folded to a space,\nto a line feed, or \t \tnon-content"#,
            "-DOC",
        ],
    );
}

#[test]
fn example_7_6_and_7_9_quoted_lines() {
    assert_events(
        concat!(
            "\" 1st non-empty\n",
            "\n",
            " 2nd non-empty \n",
            "\t3rd non-empty \"",
        ),
        &[
            "+DOC",
            r#"=VAL " 1st non-empty\n2nd non-empty 3rd non-empty "#,
            "-DOC",
        ],
    );
    assert_events(
        concat!(
            "' 1st non-empty\n",
            "\n",
            " 2nd non-empty \n",
            "\t3rd non-empty '",
        ),
        &[
            "+DOC",
            r"=VAL ' 1st non-empty\n2nd non-empty 3rd non-empty ",
            "-DOC",
        ],
    );
}

#[test]
fn example_7_7_single_quoted_characters() {
    assert_events(
        " 'here''s to \"quotes\"'",
        &["+DOC", "=VAL 'here's to \"quotes\"", "-DOC"],
    );
}

#[test]
fn example_7_10_plain_characters() {
    assert_events_that_github_rejects(
        indoc! {r#"
            # Outside flow collection:
            - ::vector
            - ": - ()"
            - Up, up, and away!
            - -123
            - http://example.com/foo#bar
            # Inside flow collection:
            - [ ::vector,
              ": - ()",
              "Up, up, and away!",
              -123,
              http://example.com/foo#bar ]"#},
        &[
            "value-indicator-without-key",
            "missing-flow-entry-separator",
        ],
        &[
            "+DOC",
            "+SEQ",
            "=VAL :::vector",
            "=VAL \": - ()",
            "=VAL :Up, up, and away!",
            "=VAL :-123",
            "=VAL :http://example.com/foo#bar",
            "+SEQ []",
            "+MAP {}",
            "=VAL :",
            "=VAL :",
            "-MAP",
            "+MAP {}",
            "=VAL :",
            "=VAL :vector",
            "-MAP",
            "=VAL \": - ()",
            "=VAL \"Up, up, and away!",
            "=VAL :-123",
            "=VAL :http://example.com/foo#bar",
            "-SEQ",
            "-SEQ",
            "-DOC",
        ],
    );
}

#[test]
fn example_7_11_plain_implicit_keys() {
    assert_events(
        indoc! {r#"
            implicit block key : [
              implicit flow key : value,
             ]"#},
        &[
            "+DOC",
            "+MAP",
            "=VAL :implicit block key",
            "+SEQ []",
            "+MAP {}",
            "=VAL :implicit flow key",
            "=VAL :value",
            "-MAP",
            "-SEQ",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_7_12_plain_lines() {
    assert_events(
        concat!(
            "1st non-empty\n",
            "\n",
            " 2nd non-empty \n",
            "\t3rd non-empty",
        ),
        &[
            "+DOC",
            r"=VAL :1st non-empty\n2nd non-empty 3rd non-empty",
            "-DOC",
        ],
    );
}

#[test]
fn example_7_13_flow_sequence() {
    assert_events(
        indoc! {r#"
            - [ one, two, ]
            - [three ,four]"#},
        &[
            "+DOC",
            "+SEQ",
            "+SEQ []",
            "=VAL :one",
            "=VAL :two",
            "-SEQ",
            "+SEQ []",
            "=VAL :three",
            "=VAL :four",
            "-SEQ",
            "-SEQ",
            "-DOC",
        ],
    );
}

#[test]
fn example_7_14_flow_sequence_entries() {
    assert_events(
        indoc! {r#"
            [
            "double
             quoted", 'single
                       quoted',
            plain
             text, [ nested ],
            single: pair,
            ]"#},
        &[
            "+DOC",
            "+SEQ []",
            "=VAL \"double quoted",
            "=VAL 'single quoted",
            "=VAL :plain text",
            "+SEQ []",
            "=VAL :nested",
            "-SEQ",
            "+MAP {}",
            "=VAL :single",
            "=VAL :pair",
            "-MAP",
            "-SEQ",
            "-DOC",
        ],
    );
}

#[test]
fn example_7_15_flow_mappings() {
    assert_events(
        indoc! {r#"
            - { one : two , three: four , }
            - {five: six,seven : eight}"#},
        &[
            "+DOC",
            "+SEQ",
            "+MAP {}",
            "=VAL :one",
            "=VAL :two",
            "=VAL :three",
            "=VAL :four",
            "-MAP",
            "+MAP {}",
            "=VAL :five",
            "=VAL :six",
            "=VAL :seven",
            "=VAL :eight",
            "-MAP",
            "-SEQ",
            "-DOC",
        ],
    );
}

#[test]
fn example_7_16_flow_mapping_entries() {
    assert_events(
        indoc! {r#"
            {
            ? explicit: entry,
            implicit: entry,
            ?
            }"#},
        &[
            "+DOC",
            "+MAP {}",
            "=VAL :explicit",
            "=VAL :entry",
            "=VAL :implicit",
            "=VAL :entry",
            "=VAL :",
            "=VAL :",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_7_17_flow_mapping_separate_values() {
    assert_events_that_github_rejects(
        indoc! {r#"
            {
            unquoted : "separate",
            http://foo.com,
            omitted value:,
            : omitted key,
            }"#},
        &["value-indicator-without-key"],
        &[
            "+DOC",
            "+MAP {}",
            "=VAL :unquoted",
            "=VAL \"separate",
            "=VAL :http://foo.com",
            "=VAL :",
            "=VAL :omitted value",
            "=VAL :",
            "=VAL :",
            "=VAL :omitted key",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_7_18_flow_mapping_adjacent_values() {
    assert_events(
        indoc! {r#"
            {
            "adjacent":value,
            "readable":value,
            "empty":
            }"#},
        &[
            "+DOC",
            "+MAP {}",
            "=VAL \"adjacent",
            "=VAL :value",
            "=VAL \"readable",
            "=VAL :value",
            "=VAL \"empty",
            "=VAL :",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_7_19_and_7_20_single_pair_flow_mappings() {
    assert_events(
        indoc! {r#"
            [
            foo: bar
            ]"#},
        &[
            "+DOC",
            "+SEQ []",
            "+MAP {}",
            "=VAL :foo",
            "=VAL :bar",
            "-MAP",
            "-SEQ",
            "-DOC",
        ],
    );
    assert_events(
        indoc! {r#"
            [
            ? foo
             bar : baz
            ]"#},
        &[
            "+DOC",
            "+SEQ []",
            "+MAP {}",
            "=VAL :foo bar",
            "=VAL :baz",
            "-MAP",
            "-SEQ",
            "-DOC",
        ],
    );
}

#[test]
fn example_7_21_single_pair_implicit_entries() {
    assert_events_that_github_rejects(
        indoc! {r#"
            - [ YAML : separate ]
            - [ : empty key entry ]
            - [ {JSON: like}:adjacent ]"#},
        &["value-indicator-without-key"],
        &[
            "+DOC",
            "+SEQ",
            "+SEQ []",
            "+MAP {}",
            "=VAL :YAML",
            "=VAL :separate",
            "-MAP",
            "-SEQ",
            "+SEQ []",
            "+MAP {}",
            "=VAL :",
            "=VAL :empty key entry",
            "-MAP",
            "-SEQ",
            "+SEQ []",
            "+MAP {}",
            "+MAP {}",
            "=VAL :JSON",
            "=VAL :like",
            "-MAP",
            "=VAL :adjacent",
            "-MAP",
            "-SEQ",
            "-SEQ",
            "-DOC",
        ],
    );
}

#[test]
fn example_7_23_and_7_24_flow_content() {
    assert_events(
        indoc! {r#"
            - [ a, b ]
            - { a: b }
            - "a"
            - 'b'
            - c"#},
        &[
            "+DOC", "+SEQ", "+SEQ []", "=VAL :a", "=VAL :b", "-SEQ", "+MAP {}", "=VAL :a",
            "=VAL :b", "-MAP", "=VAL \"a", "=VAL 'b", "=VAL :c", "-SEQ", "-DOC",
        ],
    );
    assert_events(
        indoc! {r#"
            - !!str "a"
            - 'b'
            - &anchor "c"
            - *anchor
            - !!str"#},
        &[
            "+DOC",
            "+SEQ",
            "=VAL <tag:yaml.org,2002:str> \"a",
            "=VAL 'b",
            "=VAL &anchor \"c",
            "=ALI *anchor",
            "=VAL <tag:yaml.org,2002:str> :",
            "-SEQ",
            "-DOC",
        ],
    );
}

#[test]
fn example_8_1_block_scalar_header() {
    assert_events(
        indoc! {r#"
            - | # Empty header
             literal
            - >1 # Indentation indicator
              folded
            - |+ # Chomping indicator
             keep

            - >1- # Both indicators
              strip
        "#},
        &[
            "+DOC",
            "+SEQ",
            r"=VAL |literal\n",
            r"=VAL > folded\n",
            r"=VAL |keep\n\n",
            "=VAL > strip",
            "-SEQ",
            "-DOC",
        ],
    );
}

#[test]
fn example_8_2_block_indentation_indicator() {
    assert_events_that_github_rejects(
        concat!(
            "- |\n",
            " detected\n",
            "- >\n",
            " \n",
            "  \n",
            "  # detected\n",
            "- |1\n",
            "  explicit\n",
            "- >\n",
            " \t\n",
            " detected\n",
        ),
        &["tab-in-indentation"],
        &[
            "+DOC",
            "+SEQ",
            r"=VAL |detected\n",
            r"=VAL >\n\n# detected\n",
            r"=VAL | explicit\n",
            r"=VAL >\ndetected\n",
            "-SEQ",
            "-DOC",
        ],
    );
}

#[test]
fn example_8_3_invalid_block_scalar_indentation_reports_errors() {
    let reported: Vec<_> = [
        concat!("- |\n", "  \n", " text",),
        indoc! {r#"
            - >
              text
             text"#},
        indoc! {r#"
            - |2
             text"#},
    ]
    .into_iter()
    .map(|input| events_with_diagnostics(input).1)
    .collect();
    similar_asserts::assert_eq!(
        actual: reported,
        expected: [
            ["missing-sequence-entry-indicator"],
            ["missing-sequence-entry-indicator"],
            ["missing-sequence-entry-indicator"],
        ]
    );
}

#[test]
fn example_8_4_chomping_final_line_break() {
    assert_events(
        indoc! {r#"
            strip: |-
              text
            clip: |
              text
            keep: |+
              text
        "#},
        &[
            "+DOC",
            "+MAP",
            "=VAL :strip",
            "=VAL |text",
            "=VAL :clip",
            r"=VAL |text\n",
            "=VAL :keep",
            r"=VAL |text\n",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_8_5_chomping_trailing_lines() {
    assert_events(
        concat!(
            " # Strip\n",
            "  # Comments:\n",
            "strip: |-\n",
            "  # text\n",
            "  \n",
            " # Clip\n",
            "  # comments:\n",
            "\n",
            "clip: |\n",
            "  # text\n",
            " \n",
            " # Keep\n",
            "  # comments:\n",
            "\n",
            "keep: |+\n",
            "  # text\n",
            "\n",
            " # Trail\n",
            "  # Comments\n",
        ),
        &[
            "+DOC",
            "+MAP",
            "=VAL :strip",
            "=VAL |# text",
            "=VAL :clip",
            r"=VAL |# text\n",
            "=VAL :keep",
            r"=VAL |# text\n\n",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_8_6_empty_scalar_chomping() {
    assert_events(
        indoc! {r#"
            strip: >-

            clip: >

            keep: |+

        "#},
        &[
            "+DOC",
            "+MAP",
            "=VAL :strip",
            "=VAL >",
            "=VAL :clip",
            "=VAL >",
            "=VAL :keep",
            r"=VAL |\n",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_8_7_to_8_9_literal_and_folded_content() {
    assert_events(
        concat!("|\n", " literal\n", " \ttext\n", "\n",),
        &["+DOC", r"=VAL |literal\n\ttext\n", "-DOC"],
    );
    assert_events(
        concat!(
            "|\n",
            " \n",
            "  \n",
            "  literal\n",
            "   \n",
            "  \n",
            "  text\n",
            "\n",
            " # Comment\n",
        ),
        &["+DOC", r"=VAL |\n\nliteral\n \n\ntext\n", "-DOC"],
    );
    assert_events(
        indoc! {r#"
            >
             folded
             text

        "#},
        &["+DOC", r"=VAL >folded text\n", "-DOC"],
    );
}

#[test]
fn example_8_10_folded_lines() {
    assert_events(
        indoc! {r#"
            >

             folded
             line

             next
             line
               * bullet

               * list
               * lines

             last
             line

            # Comment
        "#},
        &[
            "+DOC",
            r"=VAL >\nfolded line\nnext line\n  * bullet\n\n  * list\n  * lines\n\nlast line\n",
            "-DOC",
        ],
    );
}

#[test]
fn example_8_14_to_8_16_block_collections() {
    assert_events(
        indoc! {r#"
            block sequence:
              - one
              - two : three
        "#},
        &[
            "+DOC",
            "+MAP",
            "=VAL :block sequence",
            "+SEQ",
            "=VAL :one",
            "+MAP",
            "=VAL :two",
            "=VAL :three",
            "-MAP",
            "-SEQ",
            "-MAP",
            "-DOC",
        ],
    );
    assert_events(
        indoc! {r#"
            - # Empty
            - |
             block node
            - - one # Compact
              - two # sequence
            - one: two # Compact mapping
        "#},
        &[
            "+DOC",
            "+SEQ",
            "=VAL :",
            r"=VAL |block node\n",
            "+SEQ",
            "=VAL :one",
            "=VAL :two",
            "-SEQ",
            "+MAP",
            "=VAL :one",
            "=VAL :two",
            "-MAP",
            "-SEQ",
            "-DOC",
        ],
    );
    assert_events(
        indoc! {r#"
            block mapping:
             key: value
        "#},
        &[
            "+DOC",
            "+MAP",
            "=VAL :block mapping",
            "+MAP",
            "=VAL :key",
            "=VAL :value",
            "-MAP",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_8_17_explicit_block_mapping_entries() {
    assert_events(
        indoc! {r#"
            ? explicit key # Empty value
            ? |
              block key
            : - one # Explicit compact
              - two # block value
        "#},
        &[
            "+DOC",
            "+MAP",
            "=VAL :explicit key",
            "=VAL :",
            r"=VAL |block key\n",
            "+SEQ",
            "=VAL :one",
            "=VAL :two",
            "-SEQ",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_8_18_implicit_block_mapping_entries() {
    assert_events_that_github_rejects(
        indoc! {r#"
            plain key: in-line value
            :  # Both empty
            "quoted key":
            - entry
        "#},
        &["value-indicator-without-key"],
        &[
            "+DOC",
            "+MAP",
            "=VAL :plain key",
            "=VAL :in-line value",
            "=VAL :",
            "=VAL :",
            "=VAL \"quoted key",
            "+SEQ",
            "=VAL :entry",
            "-SEQ",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_8_19_compact_block_mappings() {
    assert_events(
        indoc! {r#"
            - sun: yellow
            - ? earth: blue
              : moon: white
        "#},
        &[
            "+DOC",
            "+SEQ",
            "+MAP",
            "=VAL :sun",
            "=VAL :yellow",
            "-MAP",
            "+MAP",
            "+MAP",
            "=VAL :earth",
            "=VAL :blue",
            "-MAP",
            "+MAP",
            "=VAL :moon",
            "=VAL :white",
            "-MAP",
            "-MAP",
            "-SEQ",
            "-DOC",
        ],
    );
}

#[test]
fn example_8_20_block_node_types() {
    assert_events(
        indoc! {r#"
            -
              "flow in block"
            - >
             Block scalar
            - !!map # Block collection
              foo : bar
        "#},
        &[
            "+DOC",
            "+SEQ",
            "=VAL \"flow in block",
            r"=VAL >Block scalar\n",
            "+MAP <tag:yaml.org,2002:map>",
            "=VAL :foo",
            "=VAL :bar",
            "-MAP",
            "-SEQ",
            "-DOC",
        ],
    );
}

#[test]
fn example_8_21_block_scalar_nodes() {
    assert_events(
        indoc! {r#"
            literal: |2
              value
            folded:
               !foo
              >1
             value
        "#},
        &[
            "+DOC",
            "+MAP",
            "=VAL :literal",
            r"=VAL |value\n",
            "=VAL :folded",
            r"=VAL <!foo> >value\n",
            "-MAP",
            "-DOC",
        ],
    );
}

#[test]
fn example_8_22_block_collection_nodes() {
    assert_events(
        indoc! {r#"
            sequence: !!seq
            - entry
            - !!seq
             - nested
            mapping: !!map
             foo: bar
        "#},
        &[
            "+DOC",
            "+MAP",
            "=VAL :sequence",
            "+SEQ <tag:yaml.org,2002:seq>",
            "=VAL :entry",
            "+SEQ <tag:yaml.org,2002:seq>",
            "=VAL :nested",
            "-SEQ",
            "-SEQ",
            "=VAL :mapping",
            "+MAP <tag:yaml.org,2002:map>",
            "=VAL :foo",
            "=VAL :bar",
            "-MAP",
            "-MAP",
            "-DOC",
        ],
    );
}
