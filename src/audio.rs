// The jet loop and death cry are mono Microsoft IMA ADPCM. Expand them
// locally to PCM16 so playback does not depend on an installed codec.
use crate::invalid;
use std::{borrow::Cow, io};

// Keep the voice bank compressed until the script requests a clip's length
// or playback. A scene can share the same decoded data across clients.
#[derive(Clone, Debug)]
pub(crate) struct MessageClip {
    bytes: Vec<u8>,
    decoded: std::sync::OnceLock<Option<Vec<u8>>>,
}
impl From<Vec<u8>> for MessageClip {
    fn from(bytes: Vec<u8>) -> Self {
        Self {
            bytes,
            decoded: Default::default(),
        }
    }
}
impl MessageClip {
    pub fn samples(&self) -> Option<&[u8]> {
        if self.bytes.get(20..22) == Some(&[1, 0]) {
            return Some(&self.bytes);
        }
        self.decoded
            .get_or_init(|| playable(&self.bytes).ok().map(Cow::into_owned))
            .as_deref()
    }
}

const STEPS: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];

pub fn playable(data: &[u8]) -> io::Result<Cow<'_, [u8]>> {
    if !data.starts_with(b"RIFF") {
        return Ok(Cow::Borrowed(data));
    }
    if data.len() < 44 || &data[8..16] != b"WAVEfmt " {
        return Err(invalid("invalid WAV header"));
    }
    if data[20..22] == [1, 0] {
        return Ok(Cow::Borrowed(data));
    }
    if data.len() < 60
        || data[20..24] != [17, 0, 1, 0]
        || data[32..36] != [0, 2, 4, 0]
        || &data[40..44] != b"fact"
        || &data[52..56] != b"data"
    {
        return Err(invalid("unsupported IMA WAV"));
    }
    let word = |i| u32::from_le_bytes(data[i..i + 4].try_into().unwrap());
    let bytes = word(56) as usize;
    let declared = word(48) as usize;
    let tail = bytes % 512;
    // Male1 bas.clear and Fem4 def.carrier end with one and three stray bytes.
    // Their fact counts include the header nibbles. Ignore only that short tail.
    let nibble_count = matches!(declared.checked_sub(2 * bytes), Some(0 | 1));
    let stray = bytes > 512 && nibble_count;
    if (1..4).contains(&tail) && !stray {
        return Err(invalid("partial IMA header"));
    }
    let available = bytes / 512 * 1017 + (tail * 2).saturating_sub(7);
    // The stock male1 voice files count every nibble, including block headers,
    // in fact. Use only the samples present in complete and short final blocks.
    let samples = if tail > 0 && nibble_count {
        available
    } else {
        declared
    };
    if bytes > data.len() - 60 || samples > available || samples > 2_000_000 || word(24) != 22050 {
        return Err(invalid("invalid IMA length or rate"));
    }
    let mut pcm = b"RIFF".to_vec();
    pcm.extend((36 + 2 * samples as u32).to_le_bytes());
    pcm.extend(b"WAVEfmt ");
    pcm.extend(16u32.to_le_bytes());
    pcm.extend([1, 0, 1, 0]);
    pcm.extend(22050u32.to_le_bytes());
    pcm.extend(44100u32.to_le_bytes());
    pcm.extend([2, 0, 16, 0]);
    pcm.extend(b"data");
    pcm.extend((2 * samples as u32).to_le_bytes());
    for block in data[60..60 + bytes].chunks(512) {
        if pcm.len() >= 44 + 2 * samples {
            break;
        }
        let mut sample = i16::from_le_bytes([block[0], block[1]]) as i32;
        let mut index = block[2] as i32;
        if index > 88 {
            return Err(invalid("invalid IMA index"));
        }
        pcm.extend(&block[..2]);
        for &byte in &block[4..] {
            for code in [byte & 15, byte >> 4] {
                let step = STEPS[index as usize];
                let mut diff = step >> 3;
                if code & 1 != 0 {
                    diff += step >> 2;
                }
                if code & 2 != 0 {
                    diff += step >> 1;
                }
                if code & 4 != 0 {
                    diff += step;
                }
                sample = (sample + if code & 8 != 0 { -diff } else { diff }).clamp(-32768, 32767);
                index = (index + [-1, -1, -1, -1, 2, 4, 6, 8][(code & 7) as usize]).clamp(0, 88);
                pcm.extend((sample as i16).to_le_bytes());
            }
        }
    }
    pcm.truncate(44 + 2 * samples);
    Ok(Cow::Owned(pcm))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decodes_low_nibble_first_and_honors_fact_length() {
        let mut wav = vec![0; 572];
        wav[..4].copy_from_slice(b"RIFF");
        wav[8..16].copy_from_slice(b"WAVEfmt ");
        wav[20..24].copy_from_slice(&[17, 0, 1, 0]);
        wav[24..28].copy_from_slice(&22050u32.to_le_bytes());
        wav[32..36].copy_from_slice(&[0, 2, 4, 0]);
        wav[40..44].copy_from_slice(b"fact");
        wav[48] = 3;
        wav[52..56].copy_from_slice(b"data");
        wav[57] = 2;
        wav[64] = 0x87;
        let pcm = playable(&wav).unwrap();
        assert_eq!(&pcm[44..], &[0, 0, 11, 0, 9, 0]);
        assert!(playable(&wav[..571]).is_err());
        let mut short = wav[..65].to_vec();
        short[56..60].copy_from_slice(&5u32.to_le_bytes());
        short[48] = 11;
        assert_eq!(playable(&short).unwrap(), pcm);
        short[48] = 12;
        assert!(playable(&short).is_err());
        short[56] = 3;
        assert!(playable(&short).is_err());
        let mut extra = wav.clone();
        extra.push(0);
        extra[56..60].copy_from_slice(&513u32.to_le_bytes());
        extra[48..52].copy_from_slice(&1027u32.to_le_bytes());
        assert_eq!(playable(&extra).unwrap().len(), 44 + 2 * 1017);
        extra[48..52].copy_from_slice(&1018u32.to_le_bytes());
        assert!(playable(&extra).is_err());
        extra.extend([0, 0]);
        extra[56..60].copy_from_slice(&515u32.to_le_bytes());
        extra[48..52].copy_from_slice(&1030u32.to_le_bytes());
        assert_eq!(playable(&extra).unwrap().len(), 44 + 2 * 1017);
        wav[62] = 89;
        assert!(playable(&wav).is_err());
    }
}
