//! A repeatable local-core measurement. UI paint and startup require separate platform instrumentation.
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{fs, time::Instant};
fn sample(mut f: impl FnMut() -> Result<()>) -> Result<Value> {
    let mut ms = vec![];
    for _ in 0..20 {
        let start = Instant::now();
        f()?;
        ms.push(start.elapsed().as_secs_f64() * 1000.);
    }
    ms.sort_by(f64::total_cmp);
    Ok(json!({"median_ms":(ms[9]+ms[10])/2.,"p95_ms":ms[18]}))
}
fn main() -> Result<()> {
    ensure!(!cfg!(debug_assertions), "Run in release mode");
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("bench");
    let state = tmp.path().join("state");
    let paragraph =
        "日本語の入力、会議の決定事項と次回の予定を記録する。検索結果から元のメモへ戻る。🌸\n";
    let mut bytes = 0;
    for n in 0..10000 {
        let folder = root.join(format!("{:02}", n / 100));
        if n % 100 == 0 {
            fs::create_dir_all(&folder)?;
        }
        let mut body = format!("# 研究メモ {n}\n\n[[参考資料]]\n試験番号{n:05}\n\n");
        while body.len() < 10240 {
            body.push_str(paragraph);
        }
        bytes += body.len();
        fs::write(folder.join(format!("{n:05}.md")), body)?;
    }
    let call = |op: &str| {
        sanukite::execute(&json!({"op":op,"path":"00/00000.md","root":root,"stateDir":state}))
    };
    let start = Instant::now();
    let result = call("index")?;
    let initial = start.elapsed().as_secs_f64();
    ensure!(result["count"] == 10000);
    let read = sample(|| {
        call("read")?;
        Ok(())
    })?;
    let text = call("read")?["text"].as_str().unwrap().to_string();
    let parse = sample(|| {
        sanukite::execute(&json!({"op":"parse","text":text}))?;
        Ok(())
    })?;
    let large = text.repeat(102);
    let parse_long = sample(|| {
        sanukite::execute(&json!({"op":"parse","text":large}))?;
        Ok(())
    })?;
    let search = sample(|| {
        let result = sanukite::execute(
            &json!({"op":"search","query":"決定事項","limit":20,"root":root,"stateDir":state}),
        )?;
        ensure!(result.as_array().is_some_and(|items| items.len() == 20));
        Ok(())
    })?;
    let plugin = sample(|| {
        let answer = sanukite::evaluate(
            include_str!("../../../plugins/markdown-list/main.js"),
            "markdownList",
            "・会議",
        )?;
        ensure!(answer["replacement"] == "- 会議");
        Ok(())
    })?;
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "documents":10000,"bytes":bytes,"initial_index_seconds":initial,
            "read":read,"parse":parse,"parse_1MiB":parse_long,"search_top_20":search,"plugin":plugin
        }))?
    );
    Ok(())
}
