use anyhow::{ensure, Context, Result};
use std::process::{Output, Stdio};
use std::time::Duration;
use tokio::process::Command;
use tokio::time::timeout;

async fn user_smoke(args: &[&str]) -> Result<Output> {
    timeout(
        Duration::from_secs(90),
        Command::new(env!("CARGO_BIN_EXE_maverick"))
            .arg("user-smoke")
            .args(args)
            .env_remove("RUST_LOG")
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .context("user-smoke process timed out")?
    .context("run ordinary user-smoke command")
}

fn assert_success(output: Output, carrier: &str) -> Result<()> {
    // Report fixed checks and exit status, never dump captured process output.
    ensure!(
        output.status.success(),
        "user-smoke failed with status {}",
        output.status
    );
    let stdout = String::from_utf8(output.stdout).context("user-smoke stdout is not UTF-8")?;
    ensure!(
        stdout
            .lines()
            .filter(|line| line.starts_with("carrier: "))
            .eq([carrier]),
        "user-smoke reported an unexpected carrier"
    );
    for expected in [
        "wrong_credential_rejected: PASS",
        "correct_credential_roundtrip: PASS",
        "udp_session_roundtrip: PASS",
    ] {
        ensure!(
            stdout.lines().any(|line| line == expected),
            "user-smoke did not report {expected}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn default_user_smoke_remains_h2() -> Result<()> {
    assert_success(user_smoke(&[]).await?, "carrier: h2")
}

#[tokio::test]
async fn bench_compares_matched_verified_flows() -> Result<()> {
    for (bytes, h3) in [("1", false), ("16385", cfg!(feature = "experimental-h3"))] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_maverick"));
        command.args([
            "bench-local",
            "--rounds",
            "2",
            "--concurrency",
            "3",
            "--bytes",
            bytes,
        ]);
        if h3 {
            command.arg("--quiche-h3");
        }
        let output = timeout(
            Duration::from_secs(30),
            command.env_remove("RUST_LOG").kill_on_drop(true).output(),
        )
        .await??;
        ensure!(
            output.status.success(),
            "benchmark failed: {}",
            output.status
        );
        let report = String::from_utf8(output.stdout)?;
        ensure!(report.contains(if h3 { "carrier: h3" } else { "carrier: h2" }));
        for path in ["direct", "socks"] {
            ensure!(report.contains(&format!("{path}_successful_flows: 6")));
            ensure!(report.contains(&format!("{path}_failed_flows: 0")));
            for statistic in ["connect", "first_byte", "transfer", "total"] {
                let prefix = format!("{path}_{statistic}_ms: ");
                let row = report
                    .lines()
                    .find_map(|line| line.strip_prefix(&prefix))
                    .context("missing distribution")?;
                let mut fields = row.split_whitespace();
                let mut value = |name: &str| -> Result<f64> {
                    let ms = fields
                        .next()
                        .and_then(|f| f.strip_prefix(name))
                        .context("missing field")?
                        .parse::<f64>()?;
                    ensure!(ms.is_finite() && ms >= 0.0);
                    Ok(ms)
                };
                value("mean=")?;
                let (p50, p95, p99) = (value("p50=")?, value("p95=")?, value("p99=")?);
                ensure!(p50 <= p95 && p95 <= p99);
            }
        }
        ensure!(!report.contains("overhead_ratio") && !report.contains("avg_per_flow"));
    }
    Ok(())
}

#[cfg(feature = "experimental-h3")]
#[tokio::test]
async fn explicit_user_smoke_uses_h3() -> Result<()> {
    let output = user_smoke(&["--quiche-h3"]).await?;
    ensure!(
        !String::from_utf8_lossy(&output.stdout).contains("tls_fingerprint:"),
        "H3 self-check must not report the H2 fingerprint selector"
    );
    assert_success(output, "carrier: h3")
}

#[cfg(not(feature = "experimental-h3"))]
#[tokio::test]
async fn h3_user_smoke_requires_the_build_feature() -> Result<()> {
    let output = user_smoke(&["--quiche-h3"]).await?;
    ensure!(!output.status.success(), "unsupported H3 smoke succeeded");
    ensure!(
        output.stdout.is_empty(),
        "unsupported H3 smoke produced output instead of rejecting before startup"
    );
    let stderr = String::from_utf8(output.stderr).context("user-smoke stderr is not UTF-8")?;
    ensure!(
        stderr.contains("--quiche-h3 requires a build with --features experimental-h3"),
        "missing explicit H3 build-feature error"
    );
    ensure!(
        !stderr.contains("PASS"),
        "unsupported H3 smoke reported success"
    );
    Ok(())
}
