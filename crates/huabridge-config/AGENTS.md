# Configuration

Sole owner of the `HUABRIDGE_*` environment-variable names and of the configuration and data
directories (`src/env.rs`; `config_directory` and `data_directory` in `src/lib.rs`).

- Add or look up every switch and path here; callers import it instead of spelling a literal.
  `scripts/check/repo.sh` rejects a `HUABRIDGE_*` literal or `.config/huabridge` elsewhere in Rust.
- Check with `scripts/check/rust.sh huabridge-config`.
- This crate is the leaf of the dependency graph: it may read the environment, and it must not
  depend on `huabridge-proto`.
