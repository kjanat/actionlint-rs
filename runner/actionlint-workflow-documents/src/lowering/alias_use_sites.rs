use crate::lowering::lowerer::Fields;
use crate::model::AliasUseSite;
use crate::template_tree::TemplateNode;
use crate::template_tree::TemplateNodeKind;

pub(crate) fn alias_uses_of(fields: &Fields<'_, '_>) -> Vec<AliasUseSite> {
    let mut sites = Vec::new();
    for (_, _, value) in &fields.values {
        collect_alias_uses(value, &mut sites);
    }
    sites.sort_unstable();
    sites.dedup();
    sites
}

fn collect_alias_uses(node: &TemplateNode<'_>, sites: &mut Vec<AliasUseSite>) {
    if let Some(alias_use) = node.reached_through_alias {
        sites.push(AliasUseSite {
            alias: alias_use.alias.span,
            anchored_node: alias_use.anchor.node_span,
        });
    }
    match &node.kind {
        TemplateNodeKind::Sequence(sequence) => {
            for item in &sequence.items {
                collect_alias_uses(item, sites);
            }
        }
        TemplateNodeKind::Mapping(mapping) => {
            for entry in &mapping.entries {
                collect_alias_uses(&entry.key, sites);
                collect_alias_uses(&entry.value, sites);
            }
        }
        TemplateNodeKind::Scalar(_) | TemplateNodeKind::Unavailable(_) => {}
    }
}
