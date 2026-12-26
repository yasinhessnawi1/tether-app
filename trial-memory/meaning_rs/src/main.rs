//! What the same model costs inside a Rust program: size, start, one text, memory.
use ort::{session::Session, value::Tensor};
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let folder = std::env::args().nth(1).unwrap();
    let start = Instant::now();
    let tok = tokenizers::Tokenizer::from_file(format!("{folder}/tokenizer.json")).map_err(|e| e.to_string())?;
    let mut model = Session::builder()?.with_intra_threads(2)?.commit_from_file(format!("{folder}/model.onnx"))?;
    let kinds = model.inputs.iter().any(|i| i.name == "token_type_ids");
    let mut one = |text: &str| -> Result<f32, Box<dyn std::error::Error>> {
        let e = tok.encode(text, true).map_err(|e| e.to_string())?;
        let n = e.get_ids().len();
        let tensor = |v: &[u32]| Tensor::from_array(([1usize, n], v.iter().map(|x| *x as i64).collect::<Vec<i64>>()));
        let mut given = ort::inputs!["input_ids" => tensor(e.get_ids())?, "attention_mask" => tensor(e.get_attention_mask())?];
        if kinds {
            given.push(("token_type_ids".into(), tensor(&vec![0; n])?.into()));
        }
        let out = model.run(given)?;
        let (_, all) = out[0].try_extract_tensor::<f32>()?;
        Ok(all.iter().sum())
    };
    one("query: a")?;
    let ready = start.elapsed().as_millis();
    let mut times: Vec<f64> = Vec::new();
    for i in 0..50 {
        let t = Instant::now();
        one(&format!("query: How long does the harbour map keep its tiles? {i}"))?;
        times.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    times.sort_by(f64::total_cmp);
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let most = status.lines().find(|l| l.starts_with("VmHWM")).unwrap_or("?").to_string();
    println!("MEMORY meaning {{\"side\":\"rust\",\"start_ms\":{ready},\"one_text_ms_p50\":{:.1},\"p95\":{:.1},\"most\":\"{most}\"}}", times[25], times[47]);
    Ok(())
}
