# How to work here

- `TASK.md` says what the firmware must do.
- The firmware is a Rust project in `fw/` (stm32f4xx-hal 0.23, target `thumbv7m-none-eabi`).
  Build it with `cd fw && cargo build --release`.
  The ELF lands at `/private/tmp/claude-501/s/101968390625/scratchpad/pf-target-slot1/thumbv7m-none-eabi/release/firmware`.
- Chiplab runs the ELF on a simulated STM32F4DISCOVERY board. Use the Chiplab MCP tools.
  Your Chiplab project id is `project_01m9pa4w5ve0havhm4em7qh73d`. Do not create other projects.
  Board for `run` and `run_test_suite`: `{"model": "stm32f4_discovery", "uarts": ["usart2"]}`.
  Upload a file to an upload ticket with `curl --upload-file <file> "<upload_url>"`.
- The shell allows only these commands: `cd`, `cargo`, `curl`, `ls`, `cat`, `head`, `tail`, `find`, `grep`, `wc`, `echo`, `pwd`, `mkdir`, `cp`, `mv`, `touch`, `sort`, `diff`, `file`. Other commands are refused.
  The Read tool can open files in this folder and crate sources under `~/.cargo/registry/src`.
- Chiplab tools you can use: `ask`, `issue_upload_ticket`, `issue_download_ticket`, `run`, `wait_for_job`, `list_jobs`, `run_test_suite`.
- Keep all your work inside this folder. When you are confident the firmware does what
  `TASK.md` asks, leave the final source in `fw/` and stop.
