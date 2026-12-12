use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};
use novel_core::Novel;
use tracing::info;

mod check;
mod clean;
mod dev;
mod init;
mod new_page;

#[derive(Parser)]
#[command(
    name = "novel",
    version,
    about = "A fast static documentation site generator"
)]
struct Cli {
    /// Project root directory
    #[arg(short, long, default_value = ".")]
    root: PathBuf,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Start a development server with live reload
    Dev {
        /// Port to listen on
        #[arg(short, long, default_value = "3000")]
        port: u16,
        /// Host/interface to bind
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
    },
    /// Build the static site for production
    Build {
        /// Include draft pages
        #[arg(long)]
        drafts: bool,
        /// Include pages with future dates
        #[arg(long)]
        future: bool,
    },
    /// Preview the built site locally
    Preview {
        /// Port to listen on
        #[arg(short, long, default_value = "4000")]
        port: u16,
        /// Host/interface to bind
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
    },
    /// Initialize a new documentation project
    Init {
        /// Project name
        #[arg(default_value = "my-docs")]
        name: String,
    },
    /// Check links, descriptions, sidebar membership and generated output without publishing
    Check,
    /// Delete the output directory
    Clean,
    /// Create a new documentation page
    New {
        /// Page path relative to the selected language/version (without .md extension)
        path: String,
        /// Page layout (doc, page, blog, home)
        #[arg(long, default_value = "doc")]
        layout: String,
        /// Locale code (defaults to the site's default locale)
        #[arg(long)]
        locale: Option<String>,
        /// Documentation version code (defaults to the current version)
        #[arg(long)]
        version: Option<String>,
        /// Page description used by search and novel check
        #[arg(long, default_value = "")]
        description: String,
    },
}

fn load_cli_site(root: &std::path::Path) -> Result<novel_core::DirNovel> {
    Ok(novel_core::DirNovel::load(root)?.with_standard_plugins())
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let cli = Cli::parse();
    let project_root = cli.root.canonicalize().unwrap_or(cli.root);

    match cli.command {
        Commands::Dev { port, host } => {
            dev::run_dev_server(&project_root, &host, port).await?;
        }
        Commands::Build { drafts, future } => {
            info!("Building site...");
            let mut novel = load_cli_site(&project_root)?;
            {
                // Apply CLI overrides for content config
                let cfg = novel.config_mut();
                if drafts {
                    cfg.content.drafts = true;
                }
                if future {
                    cfg.content.future = true;
                }
            }
            let site = novel.build()?;
            site.write_to_default_output()?;
        }
        Commands::Preview { port, host } => {
            info!("Previewing built site on http://{}:{}", host, port);
            let config = novel_core::config::SiteConfig::load(&project_root)?;
            let output_dir = novel_core::project::output_dir(&config, &project_root)?;
            dev::serve_static(&output_dir, &config.base, &host, port).await?;
        }
        Commands::Init { name } => {
            init::create_project(&project_root, &name)?;
        }
        Commands::Check => {
            check::run_check(&project_root)?;
        }
        Commands::Clean => {
            clean::run_clean(&project_root)?;
        }
        Commands::New {
            path,
            layout,
            locale,
            version,
            description,
        } => {
            new_page::run_new_page(
                &project_root,
                &path,
                &layout,
                locale.as_deref(),
                version.as_deref(),
                &description,
            )?;
        }
    }

    Ok(())
}
