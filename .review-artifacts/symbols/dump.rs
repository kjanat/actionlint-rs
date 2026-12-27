use actionlint_semantic::symbols::*;
use actionlint_semantic::*;
fn main() {
    let data = std::io::read_to_string(std::io::stdin()).unwrap();
    for case in data.split("\n===\n") {
        let (name, body) = case.split_once('\n').unwrap();
        println!("\n{name}");
        let mut b = ProjectBuilder::new();
        let mut callee = None;
        for (i, t) in body.split("\n---\n").enumerate() {
            let action = t.starts_with("name: action");
            let path = if action {
                "foo/action.yml"
            } else if i == 0 {
                ".github/workflows/check.yml"
            } else {
                ".github/workflows/called.yml"
            };
            let (k, r) = classify_named_file(path);
            let id = if name.starts_with("remote") && i == 1 {
                let loc = RemoteFileLocation {
                    path: path.into(),
                    revision: RemoteRevision {
                        repository: RemoteRepository {
                            host: RemoteRepositoryHost::GitHubDotCom,
                            owner: "org".into(),
                            name: "project".into(),
                        },
                        git_ref: "dev".into(),
                    },
                };
                b.add_remote_document(&loc, t, k, r).unwrap()
            } else {
                b.add_document(path, t, k, r).unwrap()
            };
            if i == 1 {
                callee = Some(if action {
                    UsesResolution::Action(
                        b.add_action(Action {
                            identity: ActionIdentity::DirectoryInProject { path: "foo".into() },
                            declaration: ActionDeclaration::ManifestFile { manifest: id },
                        })
                        .unwrap(),
                    )
                } else {
                    UsesResolution::ReusableWorkflow(id)
                });
            }
        }
        if let Some(target) = callee {
            let sites: Vec<_> = b.uses_sites().into_iter().map(|s| s.id).collect();
            for site in sites {
                b.resolve_uses(site, target).unwrap();
            }
        }
        let p = b.build();
        let table = SymbolTable::of(&p);
        let ex = expressions::TypedProjectExpressions::new(&p);
        for o in ex.expression_occurrences() {
            if let expressions::ExpressionMeaning::Analyzed(a) = &o.meaning {
                for prob in &a.problems {
                    println!(
                        "expr {:?} {} {}",
                        o.site,
                        o.expression.text.trim(),
                        format!("{:?}", prob.kind).split(['{', '(']).next().unwrap()
                    );
                }
            }
        }
        let desc = |t: &SymbolText| {
            let l = t.place();
            let s = p.source(l.source).unwrap();
            let line = s.text()[..l.span.start().to_usize()].matches('\n').count() + 1;
            format!(
                "{}:{} {:?}",
                l.source.index(),
                line,
                s.slice(l.span).unwrap_or("??")
            )
        };
        for d in p.documents() {
            if !d.problems().lowering_problems.is_empty() {
                println!("lowering {:?}", d.problems().lowering_problems);
            }
        }
        for (id, s) in table.symbols() {
            println!(
                "{id:?} {:?} {} {:?} runtime={}",
                s.scope.kind,
                s.name,
                s.declarations.iter().map(desc).collect::<Vec<_>>(),
                table.has_names_known_at_run_time(s.scope)
            );
        }
        for r in table.references() {
            println!(
                "  {:?} {} {} -> {:?} dynamic_scope={}",
                r.scope.kind,
                r.name,
                desc(&r.text),
                r.target,
                table.has_names_known_at_run_time(r.scope)
            );
        }
    }
}
