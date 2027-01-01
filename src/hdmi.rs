//! The TV advertises a different HDMI physical address on each input.
//! This is the port the cable leads to, independent of what the TV is showing.

const BLOCK: usize = 128;

pub(crate) fn port(edid: &[u8]) -> Option<u8> {
    if !edid.starts_with(&[0, 255, 255, 255, 255, 255, 255, 0])
        || edid.len() != (usize::from(*edid.get(126)?) + 1) * BLOCK
    {
        return None;
    }

    let mut found = None;
    for block in edid.as_chunks::<BLOCK>().0 {
        if block.iter().copied().fold(0u8, u8::wrapping_add) != 0 {
            return None;
        }
        // CTA extensions can follow a block map or other extensions.
        if block[0] != 2 || block[2] == 0 {
            continue;
        }
        let mut data = block[..127].get(4..usize::from(block[2]))?;
        while let Some((&header, rest)) = data.split_first() {
            let (payload, next) = rest.split_at_checked(usize::from(header & 31))?;
            data = next;
            // HDMI Licensing vendor block. The three identifier bytes are little endian.
            if header >> 5 != 3 || !payload.starts_with(&[3, 12, 0]) {
                continue;
            }
            let address = *payload.get(3)?;
            let input = address >> 4;
            // Accept direct connections only. A receiver or switch can add more hops.
            if !(1..=4).contains(&input)
                || address & 15 != 0
                || *payload.get(4)? != 0
                || found.is_some_and(|old| old != input)
            {
                return None;
            }
            found = Some(input);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checksum(bytes: &mut [u8]) {
        for block in bytes.as_chunks_mut::<BLOCK>().0 {
            block[127] = 0u8.wrapping_sub(block[..127].iter().copied().fold(0u8, u8::wrapping_add));
        }
    }

    fn sample(address: [u8; 2]) -> Vec<u8> {
        let mut bytes = vec![0; BLOCK * 4];
        bytes[..8].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 0]);
        bytes[126] = 3;
        bytes[BLOCK] = 0xf0;
        let cta = &mut bytes[BLOCK * 2..];
        cta[..11].copy_from_slice(&[2, 3, 13, 0, 0x42, 16, 4, 0x65, 3, 12, 0]);
        cta[11..13].copy_from_slice(&address);
        cta[BLOCK] = 0x70;
        checksum(&mut bytes);
        bytes
    }

    #[test]
    fn finds_direct_ports_beyond_the_first_extension() {
        for input in 1..=4 {
            assert_eq!(port(&sample([input << 4, 0])), Some(input));
        }
        for invalid in [[0, 0], [0x50, 0], [0x31, 0], [0x30, 1], [255, 255]] {
            assert_eq!(port(&sample(invalid)), None);
        }
    }

    #[test]
    fn ignores_truncated_corrupt_or_conflicting_data() {
        let bytes = sample([0x30, 0]);
        for len in 0..bytes.len() {
            assert_eq!(port(&bytes[..len]), None);
        }
        let mut corrupt = bytes.clone();
        corrupt[BLOCK * 2 + 11] = 0x40;
        assert_eq!(port(&corrupt), None);
        for (offset, value) in [(2, 0), (2, 3), (2, 128), (7, 0x64), (7, 0x66), (8, 0)] {
            let mut bad = bytes.clone();
            bad[BLOCK * 2 + offset] = value;
            checksum(&mut bad);
            assert_eq!(port(&bad), None);
        }
        let mut conflict = bytes;
        conflict.copy_within(BLOCK * 2..BLOCK * 3, BLOCK * 3);
        conflict[BLOCK * 3 + 11] = 0x10;
        checksum(&mut conflict);
        assert_eq!(port(&conflict), None);
    }
}
