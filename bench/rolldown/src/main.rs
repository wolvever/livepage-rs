use rolldown::{Bundler, BundlerOptions, OutputFormat};
use std::time::Instant;

#[tokio::main(worker_threads = 2)]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let start = Instant::now();
    let mut bundler = Bundler::new(BundlerOptions {
        input: Some(vec!["./vendor-input.js".to_string().into()]),
        cwd: Some(std::env::current_dir()?),
        format: Some(OutputFormat::Iife),
        minify: Some(true.into()),
        define: Some(
            [(
                "process.env.NODE_ENV".to_owned(),
                "\"production\"".to_owned(),
            )]
            .into_iter()
            .collect(),
        ),
        ..Default::default()
    })?;
    let output = bundler.generate().await?;
    let bundle = start.elapsed();
    for asset in output.assets {
        println!(
            "{} {} {}",
            asset.filename(),
            asset.content_as_bytes().len(),
            bundle.as_secs_f64() * 1000.
        );
        std::fs::write("vendor-output.js", asset.content_as_bytes())?;
    }
    Ok(())
}
