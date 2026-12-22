use std::io::{Read, Seek, SeekFrom};

use librqbit::ManagedTorrent;
use sha1::{Digest, Sha1};

/// Retorna (peças verificadas, peças ausentes/corrompidas).
/// Considera apenas peças pertencentes a arquivos selecionados.
pub(crate) fn verify_integrity(handle: &ManagedTorrent) -> Result<(usize, usize), String> {
    let metadata = handle
        .with_metadata(Clone::clone)
        .map_err(|e| e.to_string())?;
    let info = metadata.info.info();
    let lengths = metadata.info.lengths();
    let output = handle.output_folder();
    let only_files = handle.only_files();

    let mut total = 0;
    let mut bad = 0;

    for piece_idx in 0..lengths.total_pieces() {
        let piece = lengths
            .validate_piece_index(piece_idx)
            .ok_or("Invalid piece index")?;
        let start = lengths.piece_offset(piece);
        let end = start + u64::from(lengths.piece_length(piece));

        let parts = || {
            metadata
                .file_infos
                .iter()
                .enumerate()
                .filter(move |(_, f)| {
                    f.len > 0 && f.offset_in_torrent < end && f.offset_in_torrent + f.len > start
                })
        };

        let wanted = parts().any(|(i, f)| {
            !f.attrs.padding && only_files.as_ref().map_or(true, |s| s.contains(&i))
        });
        if !wanted {
            continue;
        }
        total += 1;

        let mut hasher = Sha1::new();
        let ok = parts().try_for_each(|(_, f)| -> std::io::Result<()> {
            let from = start.max(f.offset_in_torrent);
            let to = end.min(f.offset_in_torrent + f.len);
            let mut buf = vec![0u8; (to - from) as usize];
            if !f.attrs.padding {
                let mut file = std::fs::File::open(output.join(&f.relative_filename))?;
                file.seek(SeekFrom::Start(from - f.offset_in_torrent))?;
                file.read_exact(&mut buf)?;
            }
            hasher.update(&buf);
            Ok(())
        });

        if ok.is_err() || info.compare_hash(piece_idx, hasher.finalize().into()) != Some(true) {
            bad += 1;
        }
    }

    Ok((total, bad))
}