//! Opciones de línea de comandos.

use std::path::PathBuf;

use anyhow::{Context as _, bail, ensure};
use engine_ui::MapMode;

pub const USAGE: &str = "uso: battuta [--seed N] [--countries N] [--speed 0-5] [--mode politico|poblacion|regiones] [--demo] [--screenshot RUTA.png [--frames N]]";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub seed: u64,
    pub countries: u32,
    /// Velocidad inicial (0 = pausa).
    pub speed: u8,
    /// Si se indica, guarda una captura tras `frames` frames y sale.
    pub screenshot: Option<PathBuf>,
    pub frames: u32,
    pub mode: MapMode,
    /// Da órdenes de marcha de demostración al arrancar.
    pub demo: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            seed: 1444,
            countries: 24,
            speed: 0,
            screenshot: None,
            frames: 60,
            mode: MapMode::Political,
            demo: false,
        }
    }
}

impl Config {
    pub fn from_args(args: impl IntoIterator<Item = String>) -> anyhow::Result<Self> {
        let mut config = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let mut value = |name: &str| {
                args.next()
                    .with_context(|| format!("falta el valor de {name}"))
            };
            match arg.as_str() {
                "--seed" => {
                    config.seed = value("--seed")?
                        .parse()
                        .context("--seed debe ser un entero")?
                }
                "--countries" => {
                    config.countries = value("--countries")?
                        .parse()
                        .context("--countries debe ser un entero")?;
                }
                "--speed" => {
                    config.speed = value("--speed")?.parse().context("--speed debe ser 0-5")?;
                    ensure!(config.speed <= 5, "--speed debe ser 0-5");
                }
                "--mode" => {
                    config.mode = match value("--mode")?.as_str() {
                        "politico" => MapMode::Political,
                        "poblacion" => MapMode::Population,
                        "regiones" => MapMode::Regions,
                        other => bail!("modo de mapa desconocido: {other}"),
                    };
                }
                "--demo" => config.demo = true,
                "--screenshot" => config.screenshot = Some(value("--screenshot")?.into()),
                "--frames" => {
                    config.frames = value("--frames")?
                        .parse()
                        .context("--frames debe ser un entero")?
                }
                "-h" | "--help" => {
                    println!("{USAGE}");
                    std::process::exit(0);
                }
                other => bail!("argumento desconocido: {other}"),
            }
        }
        Ok(config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> anyhow::Result<Config> {
        Config::from_args(args.iter().map(|s| (*s).to_owned()))
    }

    #[test]
    fn parses_flags() -> anyhow::Result<()> {
        assert_eq!(parse(&[])?, Config::default());
        let c = parse(&[
            "--seed",
            "7",
            "--countries",
            "3",
            "--speed",
            "2",
            "--screenshot",
            "a.png",
        ])?;
        assert_eq!((c.seed, c.countries, c.speed), (7, 3, 2));
        assert_eq!(c.screenshot, Some("a.png".into()));
        assert!(parse(&["--speed", "9"]).is_err());
        assert_eq!(parse(&["--mode", "regiones"])?.mode, MapMode::Regions);
        assert!(parse(&["--mode", "x"]).is_err());
        assert!(parse(&["--seed"]).is_err());
        assert!(parse(&["--nope"]).is_err());
        Ok(())
    }
}
