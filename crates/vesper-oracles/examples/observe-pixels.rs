//! Independent PNG decoder for the shot fixture. The Vesper driver checks
//! format, scaling, re-rendering and the golden file.
use std::error::Error;
use std::fs::File;
use std::io::BufReader;

fn main() -> Result<(), Box<dyn Error>> {
    let path = std::env::args_os().nth(1).ok_or("expected PNG file")?;
    let mut reader = png::Decoder::new(BufReader::new(File::open(path)?)).read_info()?;
    let size = reader
        .output_buffer_size()
        .ok_or("PNG too large for this platform")?;
    let mut pixels = vec![0; size];
    let frame = reader.next_frame(&mut pixels)?;
    let digest = blake3::hash(&pixels[..frame.buffer_size()]);
    println!(
        r#"{{"color":"{:?}","bits":"{:?}","width":{},"height":{},"digest":"{digest}"}}"#,
        frame.color_type, frame.bit_depth, frame.width, frame.height
    );
    Ok(())
}
