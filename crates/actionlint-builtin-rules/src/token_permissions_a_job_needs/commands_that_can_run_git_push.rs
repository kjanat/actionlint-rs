use std::collections::BTreeSet;

/// These programs and shell keywords run the command that stands after them.
const PROGRAMS_THAT_RUN_THEIR_ARGUMENTS: &[&str] = &[
    "do",
    "elif",
    "else",
    "env",
    "if",
    "ionice",
    "nice",
    "nohup",
    "setsid",
    "start-process",
    "stdbuf",
    "sudo",
    "then",
    "time",
    "timeout",
    "until",
    "while",
    "xargs",
    "xvfb-run",
];

const SHELLS: &[&str] = &["bash", "dash", "ksh", "sh", "zsh"];

const INTERPRETERS: &[&str] = &[
    "node", "perl", "python", "python3", "ruby", "tsx", "ts-node",
];

const OPTIONS_THAT_RUN_NO_CODE_OF_THE_REPOSITORY: &[&str] =
    &["--check", "--help", "--test", "--version", "-V", "-h", "-v"];

const SCRIPT_FILE_EXTENSIONS: &[&str] = &[
    ".bash", ".bat", ".cjs", ".cmd", ".js", ".mjs", ".mts", ".pl", ".ps1", ".py", ".rb", ".sh",
    ".ts",
];

/// A step reads these files to set up its environment.
const FILES_THAT_ONLY_SET_VARIABLES: &[&str] = &[
    "activate",
    ".bash_profile",
    ".bashrc",
    ".cargo/env",
    ".profile",
    "environment",
    "nvm.sh",
    "os-release",
];

/// A package manager puts the programs of the installed packages in these directories.
const DIRECTORIES_OF_INSTALLED_PROGRAMS: &[&str] = &[
    "node_modules/.bin/",
    "vendor/bin/",
    ".venv/bin/",
    "venv/bin/",
];

const DIRECTORIES_OUTSIDE_THE_WORKSPACE: &[&str] = &["~/", "CARGO_HOME", "GOPATH", "HOME"];

/// These programs run a task of the repository by its name.
const TASK_RUNNERS: &[&str] = &[
    "doit", "grunt", "gulp", "inv", "invoke", "just", "lage", "mage", "make", "nmake", "rake",
    "task", "turbo",
];

/// The first word of a task name that builds, checks or tests.
const FIRST_WORDS_OF_ORDINARY_TASKS: &[&str] = &[
    "all",
    "audit",
    "bench",
    "biome",
    "build",
    "check",
    "checks",
    "ci",
    "clean",
    "clippy",
    "compile",
    "coverage",
    "cypress",
    "default",
    "deps",
    "doc",
    "docs",
    "e2e",
    "eslint",
    "fmt",
    "format",
    "help",
    "install",
    "integration",
    "jest",
    "knip",
    "lint",
    "mocha",
    "playwright",
    "prettier",
    "rollup",
    "setup",
    "stylelint",
    "svelte",
    "test",
    "tests",
    "tsc",
    "tsup",
    "type",
    "typecheck",
    "types",
    "unit",
    "validate",
    "verify",
    "vet",
    "vite",
    "vitest",
    "vue",
    "webpack",
];

const WORDS_OF_TASKS_THAT_CHANGE_THE_REPOSITORY: &[&str] = &[
    "bump", "commit", "deploy", "publish", "push", "release", "sync", "tag", "upload",
];

/// These programs run `git push` themselves, all of them or with one of the arguments.
///
/// - `gh-pages`: [`git.js`, lines 249 to 255][gh-pages]
/// - `mkdocs gh-deploy`: [`gh_deploy.py`, lines 129 to 139][mkdocs]
///
/// [gh-pages]: https://github.com/tschaub/gh-pages/blob/48f62a750216e72c5e89058bb61dffdb8450949d/lib/git.js#L249-L255
/// [mkdocs]: https://github.com/mkdocs/mkdocs/blob/2862536793b3c67d9d83c33e0dd6d50a791928f8/mkdocs/commands/gh_deploy.py#L129-L139
const PROGRAMS_THAT_PUSH: &[(&str, &[&str])] = &[
    ("auto", &["release", "shipit"]),
    ("cargo-release", &[]),
    ("docusaurus", &["deploy"]),
    ("gh-pages", &[]),
    ("ghp-import", &["--push", "-p"]),
    ("lerna", &["publish", "version"]),
    ("mike", &["--push", "-p"]),
    ("mkdocs", &["gh-deploy"]),
    ("np", &[]),
    ("nx", &["release"]),
    ("release-it", &[]),
    ("release-plz", &["release", "release-pr"]),
    ("semantic-release", &[]),
];

const OPTIONS_WITH_A_VALUE: &[&str] = &[
    "--cwd",
    "--dir",
    "--directory",
    "--file",
    "--filter",
    "--justfile",
    "--makefile",
    "--prefix",
    "--project",
    "--workspace",
    "--working-directory",
    "-C",
    "-F",
    "-f",
    "-w",
];

/// These subcommands of a Node.js package manager run no script of `package.json` by its name.
const SUBCOMMANDS_OF_NODE_PACKAGE_MANAGERS: &[&str] = &[
    "add", "audit", "cache", "config", "create", "dedupe", "dlx", "env", "fetch", "i", "import",
    "info", "init", "install", "link", "list", "ls", "outdated", "pack", "prune", "publish",
    "rebuild", "remove", "root", "set", "store", "t", "up", "update", "upgrade", "version", "view",
    "why",
];

/// In PowerShell a variable at the start of a line is a value, and `&` calls it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScriptShellFamily {
    Posix,
    Other,
}

/// Whether the text of a command names code that can run `git push`: a script or a program of the
/// repository, code of another author from a pipe, a task with a free name, or a tool that pushes.
///
/// A word with an expansion stands as it is written.
pub(crate) struct CommandsThatCanRunGitPush<'script> {
    pub(crate) function_names: &'script BTreeSet<String>,
}

impl CommandsThatCanRunGitPush<'_> {
    /// The command that can push. For a program such as `timeout` it is the command that this
    /// program runs.
    ///
    /// `standard_input` is the text of a here-document or a here-string.
    pub(crate) fn pushing_command<'words>(
        &self,
        words: &[&'words str],
        standard_input: Option<&str>,
    ) -> Option<Vec<&'words str>> {
        let (written_name, arguments) = words.split_first()?;
        let name = program_name(written_name);
        if is_computed(name) {
            return Some(words.to_vec());
        }
        if self.function_names.contains(*written_name) {
            return None;
        }
        if PROGRAMS_THAT_RUN_THEIR_ARGUMENTS.contains(&name.to_ascii_lowercase().as_str()) {
            let command = &arguments[words_before_the_command(name, arguments)..];
            return self.pushing_command(command, standard_input);
        }
        let pushes = match name {
            "." | "source" => arguments.first().is_some_and(|file| {
                !FILES_THAT_ONLY_SET_VARIABLES
                    .iter()
                    .any(|known| file.trim_matches('"').ends_with(known))
            }),
            "eval" | "iex" | "invoke-expression" | "Invoke-Expression" => {
                self.shell_text_can_push(&arguments.join(" "), ScriptShellFamily::Posix)
            }
            "command" | "builtin" | "exec" | "call" => {
                !matches!(arguments.first(), Some(&("-v" | "-V")))
                    && self.pushing_command(arguments, standard_input).is_some()
            }
            "trap" => arguments
                .first()
                .is_some_and(|action| self.shell_text_can_push(action, ScriptShellFamily::Posix)),
            "git" => runs_git_push(arguments),
            shell if SHELLS.contains(&shell) => self.a_shell_can_push(arguments, standard_input),
            interpreter if INTERPRETERS.contains(&interpreter) => {
                self.an_interpreter_can_push(interpreter, arguments, standard_input)
            }
            "make" | "nmake" => {
                let targets: Vec<&str> = operands(arguments)
                    .into_iter()
                    .filter(|operand| !operand.contains('='))
                    .collect();
                a_task_can_push(&targets)
            }
            runner if TASK_RUNNERS.contains(&runner) => {
                let tasks: Vec<&str> = operands(arguments)
                    .into_iter()
                    .filter(|operand| *operand != "run")
                    .collect();
                a_task_can_push(&tasks[..tasks.len().min(1)])
            }
            "npm" | "pnpm" | "yarn" | "bun" => {
                self.a_node_package_manager_can_push(name, arguments)
            }
            "npx" | "bunx" | "pnpx" | "uvx" => {
                self.pushing_command(&operands(arguments), None).is_some()
            }
            "uv" | "poetry" | "pdm" | "pipenv" | "hatch" | "rye" | "pipx" | "bundle" => {
                match operands(arguments).split_first() {
                    Some((&("run" | "exec"), command)) => {
                        self.pushing_command(command, standard_input).is_some()
                    }
                    Some(_) | None => false,
                }
            }
            "mise" => match operands(arguments).split_first() {
                Some((&("run" | "r"), tasks)) => a_task_can_push(&tasks[..tasks.len().min(1)]),
                Some((&("exec" | "x"), _)) => arguments
                    .iter()
                    .position(|word| *word == "--")
                    .is_some_and(|end| {
                        self.pushing_command(&arguments[end + 1..], standard_input)
                            .is_some()
                    }),
                Some(_) | None => false,
            },
            "cargo" => cargo_can_push(arguments),
            "go" => match operands(arguments).split_first() {
                // `go run example.com/tool@v1` runs a tool from a module of its own.
                Some((&"run", target)) => {
                    target.first().is_none_or(|package| !package.contains('@'))
                }
                Some(_) | None => false,
            },
            "deno" => match operands(arguments).split_first() {
                Some((&("run" | "eval"), _)) => true,
                Some((&"task", tasks)) => a_task_can_push(&tasks[..tasks.len().min(1)]),
                Some(_) | None => false,
            },
            "dotnet" => matches!(
                operands(arguments).first(),
                Some(&("run" | "script" | "cake"))
            ),
            "mvn" | "gradle" => arguments.iter().any(|goal| {
                is_computed(goal) && !goal.starts_with('-')
                    || words_of_a_task_name(goal).any(|word| word == "release")
            }),
            name if is_a_path(name) || has_a_script_file_extension(name) => true,
            name => PROGRAMS_THAT_PUSH.iter().any(|(program, with_one_of)| {
                *program == name
                    && (with_one_of.is_empty()
                        || arguments.iter().any(|word| with_one_of.contains(word)))
            }),
        };
        pushes.then(|| words.to_vec())
    }

    fn a_shell_can_push(&self, arguments: &[&str], standard_input: Option<&str>) -> bool {
        let mut arguments = arguments.iter();
        while let Some(argument) = arguments.next() {
            if OPTIONS_THAT_RUN_NO_CODE_OF_THE_REPOSITORY.contains(argument) && *argument != "-v" {
                return false;
            }
            if matches!(*argument, "+o" | "-O" | "+O") {
                arguments.next();
                continue;
            }
            let short_options = argument
                .strip_prefix('-')
                .filter(|options| !options.starts_with('-'));
            if short_options.is_some_and(|options| options.contains('c')) {
                return arguments
                    .next()
                    .is_none_or(|text| self.shell_text_can_push(text, ScriptShellFamily::Posix));
            }
            if short_options.is_some_and(|options| options.ends_with('o')) {
                arguments.next();
                continue;
            }
            if !argument.starts_with(['-', '+']) {
                return true;
            }
        }
        standard_input.is_none_or(|text| self.shell_text_can_push(text, ScriptShellFamily::Posix))
    }

    fn an_interpreter_can_push(
        &self,
        interpreter: &str,
        arguments: &[&str],
        standard_input: Option<&str>,
    ) -> bool {
        let options_that_take_code: &[char] = if interpreter.starts_with("python") {
            &['c']
        } else {
            &['e', 'p']
        };
        for (index, argument) in arguments.iter().enumerate() {
            let rest = &arguments[index + 1..];
            if OPTIONS_THAT_RUN_NO_CODE_OF_THE_REPOSITORY.contains(argument) {
                return false;
            }
            if *argument == "-m" {
                return self.pushing_command(rest, standard_input).is_some();
            }
            let takes_code = matches!(*argument, "--eval" | "--print")
                || argument.len() <= 4
                    && argument.starts_with('-')
                    && argument.ends_with(options_that_take_code);
            if takes_code {
                return rest.first().is_none_or(|code| code_can_run_git_push(code));
            }
            if !argument.starts_with('-') {
                return true;
            }
        }
        standard_input.is_none_or(code_can_run_git_push)
    }

    fn a_node_package_manager_can_push(&self, program: &str, arguments: &[&str]) -> bool {
        let operands = operands(arguments);
        let Some((subcommand, rest)) = operands.split_first() else {
            return false;
        };
        match *subcommand {
            "run" | "run-script" => rest.first().is_some_and(|script| {
                is_a_path(script)
                    || has_a_script_file_extension(script)
                    || a_task_can_push(&[script])
            }),
            "exec" | "x" | "dlx" => self.pushing_command(rest, None).is_some(),
            "workspace" => rest
                .get(1..)
                .is_some_and(|command| self.a_node_package_manager_can_push(program, command)),
            "workspaces" => rest
                .iter()
                .position(|word| *word == "run")
                .is_some_and(|run| a_task_can_push(&rest[run + 1..rest.len().min(run + 2)])),
            known if SUBCOMMANDS_OF_NODE_PACKAGE_MANAGERS.contains(&known) => false,
            _ if program == "npm" => a_task_can_push(&[subcommand]),
            script => {
                is_a_path(script)
                    || has_a_script_file_extension(script)
                    || a_task_can_push(&[script])
            }
        }
    }

    /// Whether a line of the text of a script can push. The words of a line split at white space.
    pub(crate) fn shell_text_can_push(&self, text: &str, family: ScriptShellFamily) -> bool {
        text.lines()
            .map(|line| {
                line.trim_start_matches(|character: char| {
                    character.is_whitespace() || matches!(character, '"' | '\'' | '@')
                })
            })
            .filter(|line| {
                let first_word = line.split_whitespace().next().unwrap_or_default();
                !line.starts_with('#')
                    && !line.starts_with("::")
                    && !first_word.eq_ignore_ascii_case("rem")
            })
            .flat_map(|line| {
                let calls_a_computed_program = match family {
                    ScriptShellFamily::Posix => true,
                    ScriptShellFamily::Other => line.contains("& $") || line.contains("&$"),
                };
                line.split([';', '&', '|', '{', '}', '(', ')', '`'])
                    .map(move |command| (command, calls_a_computed_program))
            })
            .any(|(command, calls_a_computed_program)| {
                let words: Vec<&str> = command
                    .split_whitespace()
                    .map(|word| word.trim_matches(['"', '\'']))
                    .filter(|word| !word.is_empty())
                    .collect();
                match words.as_slice() {
                    [] => false,
                    [variable, "=" | "+=", value @ ..] if variable.starts_with('$') => {
                        value.first().is_some_and(|word| !is_computed(word))
                            && self.pushing_command(value, None).is_some()
                    }
                    // The dollar sign alone stands before the split `$(` of a substitution.
                    [variable, ..] if variable.starts_with('$') => {
                        calls_a_computed_program && variable.len() > 1
                    }
                    words => self.pushing_command(words, None).is_some(),
                }
            })
    }
}

/// Whether the text of a script in Python, JavaScript, Perl or Ruby starts another program.
pub(crate) fn code_can_run_git_push(code: &str) -> bool {
    [
        "child_process",
        "exec",
        "popen",
        "Popen",
        "runpy",
        "spawn",
        "subprocess",
        "system(",
    ]
    .iter()
    .any(|start_of_a_program| code.contains(start_of_a_program))
}

/// The number of options, variables and numbers before the command that a program such as
/// `timeout` or `env` runs.
fn words_before_the_command(program: &str, arguments: &[&str]) -> usize {
    let mut index = 0;
    let mut has_a_duration = program == "timeout";
    while let Some(word) = arguments.get(index) {
        let is_an_option_with_a_value = matches!(*word, "-I" | "-P" | "-d" | "-s" | "-u");
        let is_a_setting = word.starts_with('-')
            || word.contains('=')
            || !word.starts_with(|first: char| {
                first.is_ascii_alphabetic() || matches!(first, '.' | '/' | '$' | '"' | '_')
            });
        if is_an_option_with_a_value {
            index += 2;
        } else if is_a_setting {
            has_a_duration &= word.starts_with('-') || word.contains('=');
            index += 1;
        } else if std::mem::take(&mut has_a_duration) {
            index += 1;
        } else {
            break;
        }
    }
    index.min(arguments.len())
}

fn runs_git_push(arguments: &[&str]) -> bool {
    let mut arguments = arguments.iter();
    while let Some(argument) = arguments.next() {
        match *argument {
            "-c" | "-C" => {
                arguments.next();
            }
            option if option.starts_with('-') => {}
            "lfs" | "subtree" => return arguments.any(|word| *word == "push"),
            subcommand => return subcommand == "push" || is_computed(subcommand),
        }
    }
    false
}

fn cargo_can_push(arguments: &[&str]) -> bool {
    let operands: Vec<&str> = operands(arguments)
        .into_iter()
        .filter(|operand| !operand.starts_with('+'))
        .collect();
    match operands.split_first() {
        Some((&"xtask", tasks)) => {
            tasks.is_empty() || a_task_can_push(&tasks[..tasks.len().min(1)])
        }
        Some((&"make", tasks)) => a_task_can_push(&tasks[..tasks.len().min(1)]),
        Some((&("run" | "r" | "release"), _)) => true,
        Some((subcommand, _)) => is_computed(subcommand),
        None => false,
    }
}

/// The name of a program without the directory of an installed program, and the path of a file in
/// the repository as written. A Gradle or Maven wrapper counts as the tool that it starts.
fn program_name(written: &str) -> &str {
    let without_directory = written.rsplit(['/', '\\']).next().unwrap_or(written);
    match without_directory {
        "gradlew" | "gradlew.bat" => return "gradle",
        "mvnw" | "mvnw.cmd" => return "mvn",
        "configure" => return "configure",
        _ => {}
    }
    let is_installed = written.starts_with('/')
        || DIRECTORIES_OF_INSTALLED_PROGRAMS
            .iter()
            .any(|directory| written.contains(directory))
        || written.contains("/bin/")
            && DIRECTORIES_OUTSIDE_THE_WORKSPACE
                .iter()
                .any(|directory| written.contains(directory));
    let name = if is_installed {
        without_directory.trim_end_matches('"')
    } else {
        written
    };
    name.strip_suffix(".exe").unwrap_or(name)
}

fn is_computed(word: &str) -> bool {
    word.contains(['$', '`'])
}

fn is_a_path(word: &str) -> bool {
    word.contains(['/', '\\'])
}

fn has_a_script_file_extension(word: &str) -> bool {
    SCRIPT_FILE_EXTENSIONS
        .iter()
        .any(|extension| word.ends_with(extension))
}

/// The words before `--` that are neither an option nor the value of a known one.
fn operands<'words>(arguments: &[&'words str]) -> Vec<&'words str> {
    let mut words = arguments.iter().take_while(|word| **word != "--");
    let mut operands = Vec::new();
    while let Some(word) = words.next() {
        if OPTIONS_WITH_A_VALUE.contains(word) {
            words.next();
        } else if !word.starts_with('-') {
            operands.push(*word);
        }
    }
    operands
}

fn words_of_a_task_name(name: &str) -> impl Iterator<Item = String> {
    name.split(|character: char| !character.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
}

fn a_task_can_push(tasks: &[&str]) -> bool {
    tasks.iter().any(|task| {
        let starts_as_an_ordinary_task = words_of_a_task_name(task)
            .next()
            .is_some_and(|word| FIRST_WORDS_OF_ORDINARY_TASKS.contains(&word.as_str()));
        let changes_the_repository = words_of_a_task_name(task)
            .any(|word| WORDS_OF_TASKS_THAT_CHANGE_THE_REPOSITORY.contains(&word.as_str()));
        is_computed(task) || !starts_as_an_ordinary_task || changes_the_repository
    })
}
