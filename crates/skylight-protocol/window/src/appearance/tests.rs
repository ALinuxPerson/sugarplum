use sugarplum_models::WindowId;
use sugarplum_skylight_protocol_base::message::Message;
use sugarplum_skylight_protocol_base::routine::RequestMessage;

use super::*;
use crate::tests::recorded_request;

#[test]
fn a_window_alpha_is_a_window_an_opacity_and_seconds() {
    let request = SetWindowListAlpha {
        wid: WindowId(0x3f),
        alpha: 0.5,
        duration: FadeTime::from_secs_f32(0.25),
    };
    let bytes = recorded_request(
        SetWindowListAlpha::ID,
        &[0, 1, 0x3f, 0x3f00_0000, 0x3e80_0000],
    );
    assert_eq!(bytes.len(), 44);
    let message = Message::parse(&bytes).unwrap();
    assert_eq!(SetWindowListAlpha::decode(&message), Ok(request));
    assert_eq!(request.encode(), bytes);
}

#[test]
fn a_fade_time_is_a_duration_and_is_encoded_as_it_was_sent() {
    let nanos = Duration::from_nanos;
    for (sent, time) in [
        (0.0, Some(Duration::ZERO)),
        (-0.0, Some(Duration::ZERO)),
        (-1.0, Some(Duration::ZERO)),
        (f32::NEG_INFINITY, Some(Duration::ZERO)),
        (0.25, Some(nanos(250_000_000))),
        // Numbers a `Duration` rounds: a fraction with no exact nanoseconds, and less than half of one.
        (0.005_000_001, Some(nanos(5_000_001))),
        (1e-12, Some(Duration::ZERO)),
        (f32::MIN_POSITIVE / 2.0, Some(Duration::ZERO)),
        // The most a `Duration` holds is less than 2^64 seconds.
        (2.0f32.powi(63), Some(Duration::from_secs(1 << 63))),
        (2.0f32.powi(64), None),
        (f32::MAX, None),
        (f32::INFINITY, None),
        (f32::NAN, None),
        (-f32::NAN, None),
    ] {
        assert_eq!(FadeTime::from_word(sent.to_bits()).time(), time, "{sent}");
    }
    // Every sign and exponent, with the lowest, highest and some other fractions, NaNs with a payload included.
    for top in 0..0x200 {
        for fraction in [0, 1, 0x2a_aaaa, 0x40_0000, 0x55_5555, 0x7f_ffff] {
            let word = (top << 23) | fraction;
            assert_eq!(FadeTime::from_word(word).word(), word, "{word:#x}");
        }
    }
}
