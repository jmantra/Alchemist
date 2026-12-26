//! Alchemy's text preset, read into Alchemist and written back.

use lg_dsp::Plugin;
use lg_synth::logic_state::Kind;

/// A synthetic Alchemy text preset: sources B–D, main filter, master, AHDSR, LFO, arpeggiator
/// and the performance Controls reach Alchemist; a source whose granular sample isn't here
/// plays the VA oscillator (named wave); an edit rewrites only its own line.
#[test]
fn alchemy_text_preset() {
    use lg_synth::logic_state::{apply, resave};
    let mut text = String::from("\r\n<alchemypreset>\r\nName = Test\r\n<perform>\r\n_Contrl1 = 0.250\r\n_Contrl2 = 0.750\r\nPerVol = 0.794\r\n_Contrl1 = 0.250\r\n");
    for (s, on) in [(0, 1), (1, 1), (2, 0), (3, 0)] {
        let gr = if s == 1 { 1 } else { 0 };
        text += &format!("<source>\r\nSOn = {on}\r\nSFile = Alchemy/Samples/Missing/Nowhere {s}.wav\r\nSAdOn = 0\r\nSVAOn = {}\r\nSVAShpe = Alchemy/Libraries/WaveOsc/Basic/Square.raw\r\nSNsOn = 0\r\nSSpOn = 0\r\nSGrOn = {gr}\r\nSF1On = 1\r\nSAmp = 0.5000 0.0000 0\r\nSPan = 0.2500\r\nSTunCrs = 0.6000\r\nSTunFin = 0.7500\r\nSF1Cut = 0.3000\r\nSF1Res = 0.4000 0.0000 1\r\n  Type = 6\r\n", if s == 0 { 1 } else { 0 });
    }
    text += "<filters>\r\nF1On = 1\r\nF1Cut = 0.6000\r\n<master>\r\nNmVoices = 12\r\nPbUp = 7\r\nPbDown = -5\r\nAmp = 0.9000\r\nVolume = 0.5000\r\n<lfo>\r\nLfoRate = 0.5000\r\nLfoPhase = 0.2500\r\n<ahdsr>\r\nAhdSustn = 0.6000\r\nAhdRelse = 0.5000\r\n<arp>\r\nArpOct = 1.0000\r\nArpSustn = 0.3000\r\narpNumSteps = 8\r\n";
    let mut st = vec![0u8; 210];
    st.extend_from_slice(text.as_bytes());
    let mut a = lg_synth::alchemy::Alchemy::new(48000.0);
    apply(&mut a, Kind::Alchemy, &st);
    let near = |id: u32, want: f32| assert!((a.get(id) - want).abs() < 1e-3, "id {id}: {} want {want}", a.get(id));
    near(1, 0.25);
    near(2, 0.75);
    near(20, 0.5); // Volume B
    near(24, -0.5); // Pan B
    near(28, 7.2); // Tune Coarse B
    near(32, 50.0); // Tune Fine B
    near(52, 0.3); // Filter 1 Cutoff B
    near(56, 0.0); // Filter 1 Res B: modulated, the stand-in's own
    near(85, 0.6);
    near(376, 12.0);
    near(391, 7.0);
    near(396, 5.0);
    near(94, 0.9);
    near(134, 0.6);
    near(121, 0.25);
    near(lg_synth::alchemy_arp::OCTAVE, 4.0);
    near(lg_synth::alchemy_arp::LENGTH, 0.3);
    near(lg_synth::alchemy_arp::pat(0, 0), 8.0);
    assert!((a.get(99) + 18.06).abs() < 0.01, "Output Vol {}", a.get(99));
    assert!(a.get(100) > 1.0 && a.get(100) < 40.0, "LFO 1 rate {}", a.get(100));
    // source A: its VA as saved; source B: granular sample missing -> VA, granular off; C/D off
    let sq = lg_synth::alchemy::VA_SHAPES.iter().position(|n| n.eq_ignore_ascii_case("square")).map(|i| i as f32);
    if let Some(sq) = sq {
        near(301, sq);
    }
    near(297, 1.0);
    near(298, 1.0);
    near(314, 0.0);
    near(277, 1.0);
    near(278, 1.0);
    near(279, 0.0);
    // saved as loaded: byte for byte (the fallback isn't an edit); one edit: only its line
    let mut b = lg_synth::alchemy::Alchemy::new(48000.0);
    assert_eq!(resave(&mut b, Kind::Alchemy, &st, &[]), st);
    let out = resave(&mut b, Kind::Alchemy, &st, &[(20, 0.25)]);
    let got = String::from_utf8_lossy(&out[210..]).into_owned();
    assert_eq!(got.matches("SAmp = 0.2500 0.0000 0").count(), 1);
    assert_eq!(got.matches("SAmp = 0.5000 0.0000 0").count(), 3);
    assert_eq!(out.len(), st.len());
}
