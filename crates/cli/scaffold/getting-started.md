---
description: Install Novel, start a development server, and build this documentation site.
---

# Getting Started

Welcome to your new documentation site!

## Installation

```bash
cargo install novel --locked
```

## Quick Start

1. Create a new project:

```bash
novel init my-docs
cd my-docs
```

2. Start the dev server:

```bash
novel dev
```

3. Build for production:

```bash
novel build
```

## Writing Content

Create `.md` files in the `docs/` directory. They will automatically become pages.

::: tip
Use frontmatter at the top of your files to set page metadata.
:::
