//! The command-line tool, driven as a process the way a user drives it.
//!
//! The first tests need nothing installed. The rest synthesize for real, so
//! they need espeak-ng and the Kokoro model (scripts/get-models.sh); without
//! them they are skipped, unless MTTS_E2E=1, which CI sets, and then a
//! missing asset fails the run.
//!
//! The corpus snapshots pin espeak-ng 1.51, the version both release builds
//! ship, so they only run under MTTS_E2E=1. If a phonemization change is
//! intended, regenerate them with MTTS_BLESS=1 and review the diff.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;

const BIN: &str = env!("CARGO_BIN_EXE_minimal-tts");

/// A scratch directory per test, used as the working directory and, through
/// MTTS_CONFIG_DIR, as the config directory, so the user's own lexicon never
/// leaks into a run.
struct Cli {
    dir: PathBuf,
}

impl Cli {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("cli-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Cli { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    fn cmd(&self, args: &[&str]) -> Command {
        let mut c = Command::new(BIN);
        c.args(args).current_dir(&self.dir).env("MTTS_CONFIG_DIR", self.path("config"));
        c.stdout(Stdio::piped()).stderr(Stdio::piped());
        c
    }

    fn run(&self, args: &[&str]) -> Output {
        self.cmd(args).stdin(Stdio::null()).output().unwrap()
    }

    fn run_with_stdin(&self, args: &[&str], input: &str) -> Output {
        let mut child = self.cmd(args).stdin(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        child.wait_with_output().unwrap()
    }

    /// Synthesize `text` to a WAV and a TSV and read both back. The text goes
    /// in on stdin, since an argument with a `/` in it would be taken for a
    /// file path.
    fn speak(&self, name: &str, text: &str, extra: &[&str]) -> (Vec<i16>, Vec<Row>) {
        let (wav, tsv) = (format!("{name}.wav"), format!("{name}.tsv"));
        let mut args = vec!["-o", wav.as_str(), "--tsv", tsv.as_str()];
        args.extend_from_slice(extra);
        args.push("-");
        ok(self.run_with_stdin(&args, text));
        (read_wav(&self.path(&wav)), read_tsv(&self.path(&tsv)))
    }
}

/// Assert a run succeeded and return its stdout.
fn ok(out: Output) -> String {
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "exited {:?}\nstderr:\n{err}", out.status.code());
    String::from_utf8(out.stdout).expect("stdout is UTF-8")
}

/// Assert a run failed and return its stderr.
fn fails(out: Output) -> String {
    assert!(!out.status.success(), "should have failed");
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn read_wav(path: &Path) -> Vec<i16> {
    let mut r = hound::WavReader::open(path).unwrap();
    let spec = r.spec();
    assert_eq!((spec.channels, spec.sample_rate, spec.bits_per_sample), (1, 24_000, 16));
    r.samples::<i16>().map(Result::unwrap).collect()
}

fn secs(samples: &[i16]) -> f32 {
    samples.len() as f32 / 24_000.0
}

fn rms(samples: &[i16]) -> f32 {
    (samples.iter().map(|&s| (s as f32).powi(2)).sum::<f32>() / samples.len() as f32).sqrt()
}

#[derive(Debug)]
struct Row {
    start: f32,
    end: f32,
    a: usize,
    b: usize,
    word: String,
}

fn read_tsv(path: &Path) -> Vec<Row> {
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|line| {
            let f: Vec<&str> = line.split('\t').collect();
            assert_eq!(f.len(), 5, "bad row {line:?}");
            Row {
                start: f[0].parse().unwrap(),
                end: f[1].parse().unwrap(),
                a: f[2].parse().unwrap(),
                b: f[3].parse().unwrap(),
                word: f[4].to_string(),
            }
        })
        .collect()
}

/// Whether espeak-ng and the model are here. Missing assets skip the test;
/// anything else that stops a one-word synthesis is a real failure.
fn e2e() -> bool {
    static PROBE: OnceLock<Result<(), String>> = OnceLock::new();
    let probe = PROBE.get_or_init(|| {
        let out = Cli::new("probe").run(&["Probe.", "-o", "probe.wav"]);
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        match out.status.success() {
            true => Ok(()),
            false => Err(err),
        }
    });
    let required = std::env::var("MTTS_E2E").is_ok_and(|v| v == "1");
    match probe {
        Ok(()) => true,
        Err(e) if required => panic!("MTTS_E2E=1, but synthesis does not work here:\n{e}"),
        Err(e)
            if ["no libespeak-ng", "no espeak-ng-data", "no model in", "voices-v1.0.bin"]
                .iter()
                .any(|m| e.contains(m)) =>
        {
            eprintln!("skipped: needs espeak-ng and the model ({})", e.trim());
            false
        }
        Err(e) => panic!("synthesis failed:\n{e}"),
    }
}

// ------------------------------------------------------------ no assets needed

#[test]
fn help_version_and_voices_need_nothing_installed() {
    let cli = Cli::new("info");
    let help = ok(cli.run(&["--help"]));
    assert!(help.contains("Options") && help.contains("--list-voices"), "{help}");
    let version = ok(cli.run(&["--version"]));
    assert_eq!(version, format!("minimal-tts {}\n", env!("CARGO_PKG_VERSION")));
    let voices = ok(cli.run(&["--list-voices"]));
    assert!(voices.contains("  am_michael (default)\n"), "{voices}");
    assert!(voices.contains("  chad\n") && voices.contains("  bf_lily\n"), "{voices}");
}

#[test]
fn mistakes_fail_fast_with_a_useful_message() {
    let cli = Cli::new("mistakes");
    for (args, want) in [
        (&["--bogus"][..], "unknown option --bogus"),
        (&["--voice", "am_micheal", "Hi."], "did you mean am_michael?"),
        (&["--voice", "zzzzzzzzzzzz", "Hi."], "see --list-voices"),
        (&["--speed", "9", "Hi."], "between 0.5 and 2.0"),
        (&["missing/article.txt"], "no such file"),
        (&["one", "two"], "unexpected extra argument two"),
    ] {
        let err = fails(cli.run(args));
        assert!(err.contains(want), "{args:?}: {err}");
    }
}

// ------------------------------------------------------------ real synthesis

#[test]
fn corpus_phonemes_and_tokens_match_the_snapshots() {
    if !e2e() {
        return;
    }
    if std::env::var("MTTS_E2E").is_ok_and(|v| v == "1") {
        let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/corpus.txt");
        let cli = Cli::new("corpus");
        for (flag, snapshot) in
            [("--phonemes", "corpus.phonemes.txt"), ("--tokens", "corpus.tokens.txt")]
        {
            check_snapshot(&ok(cli.run(&[flag, corpus.to_str().unwrap()])), snapshot);
        }
    } else {
        eprintln!("skipped: the snapshots pin espeak-ng 1.51, run with MTTS_E2E=1 to compare");
    }
}

fn check_snapshot(actual: &str, name: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(name);
    if std::env::var_os("MTTS_BLESS").is_some() {
        std::fs::write(&path, actual).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path).unwrap_or_default();
    let (want, got): (Vec<&str>, Vec<&str>) = (want.lines().collect(), actual.lines().collect());
    if want != got {
        let mut msg = format!("{name} changed ({} lines, was {}):\n", got.len(), want.len());
        for i in 0..want.len().max(got.len()) {
            let (w, g) = (want.get(i).copied(), got.get(i).copied());
            if w != g {
                msg += &format!("  line {}\n    was {w:?}\n    now {g:?}\n", i + 1);
            }
        }
        panic!("{msg}If the change is intended, rerun with MTTS_BLESS=1 and commit {name}.");
    }
}

#[test]
fn speaks_a_wav_whose_word_timings_map_back_to_the_text() {
    if !e2e() {
        return;
    }
    let text = "The quick brown fox jumps over the lazy dog. Hello, world! How are you today?";
    let (samples, rows) = Cli::new("speak").speak("out", text, &[]);
    let dur = secs(&samples);
    assert!((2.0..12.0).contains(&dur), "{dur:.2}s of audio");
    assert!(rms(&samples) > 500.0, "nearly silent: rms {}", rms(&samples));
    let clipped = samples.iter().filter(|s| s.unsigned_abs() >= 32767).count();
    assert!(clipped * 1000 < samples.len(), "{clipped} clipped samples");

    // one row per word, in order, each pointing at its own bytes of the text
    let words: Vec<&str> = rows.iter().map(|r| r.word.as_str()).collect();
    assert_eq!(words, text.split_whitespace().collect::<Vec<_>>());
    let mut prev = 0.0;
    for r in &rows {
        assert_eq!(&text[r.a..r.b], r.word, "{r:?}");
        assert!(r.start >= prev && r.start <= r.end && r.end <= dur + 0.05, "{r:?}");
        prev = r.start;
    }
}

#[test]
fn markdown_markers_stay_silent_and_highlights_land_on_words() {
    if !e2e() {
        return;
    }
    let cli = Cli::new("markdown");
    let (plain, _) = cli.speak("plain", "Honestly this is really great.", &[]);
    let md = "Honestly **this** is *really* [great](https://example.com/some/long/path).";
    let (marked, rows) = cli.speak("marked", md, &[]);
    // reading out "asterisk" or the link target would add whole seconds
    let (a, b) = (secs(&plain), secs(&marked));
    assert!(b < a * 1.25, "{b:.2}s with markdown vs {a:.2}s without");
    let words: Vec<&str> = rows.iter().map(|r| &md[r.a..r.b]).collect();
    assert_eq!(words[..5], ["Honestly", "this", "is", "really", "great"]);
}

#[test]
fn the_user_lexicon_respells_words() {
    if !e2e() {
        return;
    }
    let cli = Cli::new("lexicon");
    std::fs::create_dir_all(cli.path("config")).unwrap();
    std::fs::write(cli.path("config/lexicon.tsv"), "kubectl\tkoob cuttle\n").unwrap();
    let respelled = ok(cli.run(&["--phonemes", "Run kubectl now"]));
    let spelled_out = ok(Cli::new("lexicon-none").run(&["--phonemes", "Run koob cuttle now"]));
    assert_eq!(respelled, spelled_out);
}

#[test]
fn stdin_to_stdout_streams_a_wav() {
    if !e2e() {
        return;
    }
    let out = Cli::new("pipe").run_with_stdin(&["-", "-o", "-"], "Piped in, piped out.");
    let wav = ok_bytes(out);
    assert_eq!(
        (&wav[..4], &wav[8..16], &wav[36..40]),
        (&b"RIFF"[..], &b"WAVEfmt "[..], &b"data"[..])
    );
    assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 24_000);
    assert!(wav.len() > 44 + 24_000, "under half a second of audio");
}

fn ok_bytes(out: Output) -> Vec<u8> {
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "exited {:?}\nstderr:\n{err}", out.status.code());
    out.stdout
}

#[test]
fn speed_and_the_blended_voice_work() {
    if !e2e() {
        return;
    }
    let cli = Cli::new("speed");
    let text = "Speaking twice as fast should take about half as long to say.";
    let (normal, _) = cli.speak("normal", text, &[]);
    // chad blends two presets; an fp16 model once turned that into silence
    let (fast, _) = cli.speak("fast", text, &["--speed", "2", "--voice", "chad"]);
    assert!(rms(&fast) > 500.0, "the blended voice is nearly silent");
    let (a, b) = (secs(&normal), secs(&fast));
    assert!(b < a * 0.7, "{b:.2}s at 2x vs {a:.2}s at 1x");
}

#[test]
fn output_is_only_ever_a_new_wav() {
    if !e2e() {
        return;
    }
    let cli = Cli::new("sink");
    let err = fails(cli.run(&["Hi.", "-o", "out.mp3"]));
    assert!(err.contains("only .wav is written directly"), "{err}");

    std::fs::write(cli.path("in.wav"), "Not really audio.").unwrap();
    let err = fails(cli.run(&["in.wav", "-o", "in.wav"]));
    assert!(err.contains("would overwrite the input"), "{err}");
    assert_eq!(std::fs::read_to_string(cli.path("in.wav")).unwrap(), "Not really audio.");

    // nothing speakable is an error, and no half-written file is left behind
    let err = fails(cli.run(&["-o", "empty.wav", "--", "---"]));
    assert!(err.contains("nothing speakable"), "{err}");
    assert!(!cli.path("empty.wav").exists() && !cli.path("empty.wav.part").exists());
}
