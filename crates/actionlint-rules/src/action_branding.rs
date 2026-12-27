use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::ActionBranding;
use actionlint_workflow_documents::model::BRANDING_COLOR_NAMES;
use actionlint_workflow_documents::model::Branding;
use actionlint_workflow_documents::model::BrandingColorName;

use crate::source_text_edits::close_spelling_rename;
use crate::source_text_edits::misspelled_or_else;
use crate::source_text_edits::report_with_fix_when_available;

pub struct ActionBrandingCheck;

pub const UNKNOWN_BRANDING_ICON: RuleCode =
    RuleCode::new("unknown-branding-icon", Severity::Warning);

/// GitHub run 49587897731 ran a step that uses an action with `branding.color: pink`.
pub const UNKNOWN_BRANDING_COLOR: RuleCode =
    RuleCode::new("unknown-branding-color", Severity::Warning);

/// The icons follow `brandingIcons` in the Go implementation. They are Feather Icons v4.28.0
/// without the icons GitHub excludes at
/// https://docs.github.com/en/actions/reference/workflows-and-actions/metadata-syntax#brandingicon
///
/// - [`branding.go`, line 20][branding-icons]
///
/// [branding-icons]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/actioncheck/branding.go#L20
const BRANDING_ICONS: &[&str] = &[
    "activity",
    "airplay",
    "alert-circle",
    "alert-octagon",
    "alert-triangle",
    "align-center",
    "align-justify",
    "align-left",
    "align-right",
    "anchor",
    "aperture",
    "archive",
    "arrow-down-circle",
    "arrow-down-left",
    "arrow-down-right",
    "arrow-down",
    "arrow-left-circle",
    "arrow-left",
    "arrow-right-circle",
    "arrow-right",
    "arrow-up-circle",
    "arrow-up-left",
    "arrow-up-right",
    "arrow-up",
    "at-sign",
    "award",
    "bar-chart-2",
    "bar-chart",
    "battery-charging",
    "battery",
    "bell-off",
    "bell",
    "bluetooth",
    "bold",
    "book-open",
    "book",
    "bookmark",
    "box",
    "briefcase",
    "calendar",
    "camera-off",
    "camera",
    "cast",
    "check-circle",
    "check-square",
    "check",
    "chevron-down",
    "chevron-left",
    "chevron-right",
    "chevron-up",
    "chevrons-down",
    "chevrons-left",
    "chevrons-right",
    "chevrons-up",
    "circle",
    "clipboard",
    "clock",
    "cloud-drizzle",
    "cloud-lightning",
    "cloud-off",
    "cloud-rain",
    "cloud-snow",
    "cloud",
    "code",
    "command",
    "compass",
    "copy",
    "corner-down-left",
    "corner-down-right",
    "corner-left-down",
    "corner-left-up",
    "corner-right-down",
    "corner-right-up",
    "corner-up-left",
    "corner-up-right",
    "cpu",
    "credit-card",
    "crop",
    "crosshair",
    "database",
    "delete",
    "disc",
    "dollar-sign",
    "download-cloud",
    "download",
    "droplet",
    "edit-2",
    "edit-3",
    "edit",
    "external-link",
    "eye-off",
    "eye",
    "fast-forward",
    "feather",
    "file-minus",
    "file-plus",
    "file-text",
    "file",
    "film",
    "filter",
    "flag",
    "folder-minus",
    "folder-plus",
    "folder",
    "gift",
    "git-branch",
    "git-commit",
    "git-merge",
    "git-pull-request",
    "globe",
    "grid",
    "hard-drive",
    "hash",
    "headphones",
    "heart",
    "help-circle",
    "home",
    "image",
    "inbox",
    "info",
    "italic",
    "layers",
    "layout",
    "life-buoy",
    "link-2",
    "link",
    "list",
    "loader",
    "lock",
    "log-in",
    "log-out",
    "mail",
    "map-pin",
    "map",
    "maximize-2",
    "maximize",
    "menu",
    "message-circle",
    "message-square",
    "mic-off",
    "mic",
    "minimize-2",
    "minimize",
    "minus-circle",
    "minus-square",
    "minus",
    "monitor",
    "moon",
    "more-horizontal",
    "more-vertical",
    "move",
    "music",
    "navigation-2",
    "navigation",
    "octagon",
    "package",
    "paperclip",
    "pause-circle",
    "pause",
    "percent",
    "phone-call",
    "phone-forwarded",
    "phone-incoming",
    "phone-missed",
    "phone-off",
    "phone-outgoing",
    "phone",
    "pie-chart",
    "play-circle",
    "play",
    "plus-circle",
    "plus-square",
    "plus",
    "pocket",
    "power",
    "printer",
    "radio",
    "refresh-ccw",
    "refresh-cw",
    "repeat",
    "rewind",
    "rotate-ccw",
    "rotate-cw",
    "rss",
    "save",
    "scissors",
    "search",
    "send",
    "server",
    "settings",
    "share-2",
    "share",
    "shield-off",
    "shield",
    "shopping-bag",
    "shopping-cart",
    "shuffle",
    "sidebar",
    "skip-back",
    "skip-forward",
    "slash",
    "sliders",
    "smartphone",
    "speaker",
    "square",
    "star",
    "stop-circle",
    "sun",
    "sunrise",
    "sunset",
    "table",
    "tablet",
    "tag",
    "target",
    "terminal",
    "thermometer",
    "thumbs-down",
    "thumbs-up",
    "toggle-left",
    "toggle-right",
    "trash-2",
    "trash",
    "trending-down",
    "trending-up",
    "triangle",
    "truck",
    "tv",
    "type",
    "umbrella",
    "underline",
    "unlock",
    "upload-cloud",
    "upload",
    "user-check",
    "user-minus",
    "user-plus",
    "user-x",
    "user",
    "users",
    "video-off",
    "video",
    "voicemail",
    "volume-1",
    "volume-2",
    "volume-x",
    "volume",
    "watch",
    "wifi-off",
    "wifi",
    "wind",
    "x-circle",
    "x-square",
    "x",
    "zap-off",
    "zap",
    "zoom-in",
    "zoom-out",
];

impl Rule for ActionBrandingCheck {
    type Subject = ActionBranding;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "action-branding",
        "Validate the branding icon and color of an action manifest against what GitHub Marketplace shows",
        &[&UNKNOWN_BRANDING_ICON, &UNKNOWN_BRANDING_COLOR],
    );

    fn check<'project>(
        &self,
        subject: &&'project Branding,
        context: &RuleContext<'project, ActionBranding>,
        report: &mut Reporter,
    ) {
        check_color(subject, report);
        let Some(icon) = &subject.icon else {
            return;
        };
        if BRANDING_ICONS.contains(&icon.value.to_ascii_lowercase().as_str()) {
            return;
        }
        let fix = close_spelling_rename(
            context,
            icon.span,
            &icon.value,
            BRANDING_ICONS.iter().copied(),
        );
        report_with_fix_when_available(
            report,
            &UNKNOWN_BRANDING_ICON,
            icon.span,
            misspelled_or_else(&icon.value, BRANDING_ICONS.iter().copied(), || {
                DiagnosticWording::stating(format!(
                    "branding icon \"{}\" doesn't exist",
                    icon.value
                ))
                .with_help("see https://docs.github.com/en/actions/reference/workflows-and-actions/metadata-syntax#brandingicon")
            }),
            fix,
        );
    }
}

fn check_color(branding: &Branding, report: &mut Reporter) {
    let Some(color) = &branding.color else {
        return;
    };
    let BrandingColorName::Unrecognized(text) = &color.value else {
        return;
    };
    let names: Vec<String> = BRANDING_COLOR_NAMES
        .iter()
        .map(|(_, name)| format!("\"{name}\""))
        .collect();
    report.report(
        &UNKNOWN_BRANDING_COLOR,
        color.span,
        DiagnosticWording::stating(format!("branding color \"{text}\" doesn't exist"))
            .with_help(format!("use one of {}", names.join(", "))),
    );
}
