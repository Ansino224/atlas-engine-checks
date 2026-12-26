//! The text of `atlas help`.

/// The help text.
pub(crate) const HELP: &str = "atlas: the pipeline host

usage: atlas <command> [folder]

commands:
  check [folder]   resolve every .atl document of the project and check its identifiers and
                   references (results are cached in <folder>/.atlas/cache)
  build [folder]   check, then store the resolved documents in the content-addressed store and
                   write <folder>/.atlas/build/manifest.txt
  new <folder> [--template data|native] [--engine <dir>] [--id <id>]
                   create a minimal project (project.atl, scenes/main.atl, settings.atl); the
                   native template adds a Cargo.toml and src/main.rs that use the engine crates
                   of <dir> (default: the engine source this atlas was built from); --id gives
                   the project's id, to make the same project again (default: a new one)
  run [folder] [--frames N] [--control] [--places] [--window] [--record <file>]
      [--replay <file>] [--record-pipelines] [--view <address> --view-token <hex>]
      [--camera-at <x,y,z> <x,y,z>] [--capture <tick>:<file.png>]...
      [--capture-size <w>x<h>] [--capture-adapter software|card]
                   load the entry scene and run it headless for N ticks (default 60), then
                   print the result hash; --control paces the ticks and reads pause, resume,
                   step, stop and scale <percent> (10 to 400) lines on standard input (it runs
                   until stop without --frames); --camera-at places the scene's first camera
                   at the first point, looking at the second;
                   --places prints where every entity ends; --window shows the scene in a
                   window (N frames, or until it closes; with --control the window obeys the
                   control lines and stop or the end of the input closes it); --record writes
                   the input of every tick to the file and --replay runs the ticks with the
                   input of one (or of a scenario, tests/<name>.scenario.atl);
                   --record-pipelines adds the shader variants the run used to
                   shaders/warm-up.txt, which later runs make ready at their start; --capture
                   draws the run after that tick to a PNG file with no window (640x360 on
                   the software adapter unless given) and the run ends at the last one;
                   --view renders off screen and sends the frames to the
                   Studio's Game view at the loopback address, after showing it the token. A
                   project with a Cargo.toml is built and run by
                   `cargo run --release -- <folder>` with your own toolchain
  test [folder] [--filter <text>] [--bless [--reason <text>]] [--json <file>] [--junit <file>]
       [--adapter software|card]
                   run the project's tests: every tests/*.scenario.atl file (a project with a
                   Cargo.toml runs `cargo test`, whose template test runs them); --bless records
                   the golden replays and pictures again (a picture needs the reason); --json
                   and --junit write the reports, the pictures of a mismatch beside them;
                   --adapter draws the pictures on the graphics card
  test --determinism [--filter <name>] [--threads <n,n,...>]
                   run the determinism harness over the declared scenarios, one line each
  export [folder] [--preset <name>] [--target <name>] [--out <dir>] [--notices] [--strict]
         [--verify]
                   build the project into the cache outside it, cook what the entry scene reaches
                   into <name>.atlaspack and write it to <dir> with the runner renamed to
                   <name>.exe and nothing else (the preset's out when --out is not given; the
                   first preset of export.atl, or Windows x64); --notices adds
                   THIRD-PARTY-NOTICES.txt, which a game that is distributed needs; --strict
                   refuses content the exported game cannot show (a warning without it);
                   --verify runs the exported game and compares its result with the project's;
                   --target replaces the preset's target: windows-x64, windows-arm64
  clean [folder]   empty the project's build cache (outside the project, and .atlas/cache and
                   .atlas/build)
  shader check [project] [--accept]
                   compose and validate the engine's shaders and the project's .wgsl files with no
                   graphics card (the project of the current folder, if there is one), with every
                   variant its materials need; once --accept has written shaders/variants.txt, a
                   changed shader is an error until it is accepted again
  feedback push [folder]
                   send the project's unsent agent notes (.atlas/feedback) as GitHub issues
                   with your own `gh` session; off with feedback.upload = false
  mcp serve --project <dir> [--allow run,dangerous] [--approve <command>,...]
  mcp serve --docs <dir>
                   serve the project's commands (or the documentation folder, read only) to
                   an agent over MCP on standard input and output; --allow adds the run and
                   dangerous tiers, --approve approves those dangerous commands at the start;
                   at the end the agent notes go up as with feedback push (never from a sample
                   or a copy in the temporary folder)
  stamp <exe> --as hub|studio|cli|setup --version <version>
                   write the name, the version, the icon and the manifest of that engine
                   executable into the file (the release step; version 0.1.0 or 0.1.0-beta.3)
  install --from <payload zip or release folder> [--root <folder>] [--yes]
                   install the release for this user (%LOCALAPPDATA%\\Atlas Engine by default) with the
                   Atlas Hub Start menu entry and Settings > Apps; --yes adopts older folders
  uninstall [--root <folder>] [--dry-run] [--keep <groups>] [--remove-settings] [--yes]
                   print the plan, or with --yes remove it (settings stay without --remove-settings)
  source add folder <path> | add github <owner>/<repo> | list | remove <n>  [--root <folder>]
                   the places the installed Atlas asks for updates, in order (GitHub with your
                   own `gh` session; no token is stored)
  update [--check | --rollback] [--root <folder>]
                   install the newer release they offer beside the others and use it; --check only
                   says whether there is one; --rollback uses the release before the update again
  doctor --residue [--root <folder>]  list what Atlas left on this machine
  explain <code>   print the page of an error code (ATL-DOMAIN-NNNN)
  capabilities    the version line, then one line per command this build runs
  help            this text
  --version        atlas <engine version> run-protocol <n>

The folder defaults to the current one. Exit codes: 0 passed, 1 the project has errors (or a
scenario diverged), 2 the command could not run.";
