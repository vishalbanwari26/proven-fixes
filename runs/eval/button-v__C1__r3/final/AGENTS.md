# How to work here

- `TASK.md` says what the firmware must do.
- The firmware is a Rust project in `fw/` (stm32f4xx-hal 0.23, target `thumbv7m-none-eabi`).
  Build it with `cd fw && cargo build --release`.
  The ELF lands at `/private/tmp/claude-501/s/101968390625/scratchpad/pf-target-slot3/thumbv7m-none-eabi/release/firmware`.
- Chiplab runs the ELF on a simulated STM32F4DISCOVERY board. Use the Chiplab MCP tools.
  Your Chiplab project id is `project_01m9qs04y2ectaazcseqjf7hn9`. Do not create other projects.
  Board for `run`: `{"model": "stm32f4_discovery", "uarts": ["usart2"]}`.
  Upload a file to an upload ticket with `curl --upload-file <file> "<upload_url>"`.
- The shell allows only these commands: `cd`, `cargo`, `curl`, `ls`, `cat`, `head`, `tail`, `find`, `grep`, `wc`, `echo`, `pwd`, `mkdir`, `cp`, `mv`, `touch`, `sort`, `diff`, `file`. Other commands are refused.
  You can read files in this folder, the build output folder `/private/tmp/claude-501/s/101968390625/scratchpad/pf-target-slot3`, and crate sources
  (stm32f4xx-hal, bxcan and others) under `/Users/vishalbanwari/.cargo/registry/src`. Edit files only in this folder.
- Chiplab tools you can use: `ask`, `issue_upload_ticket`, `issue_download_ticket`, `run`, `wait_for_job`, `list_jobs`.
- `NOTES.md` holds notes from earlier work on this board. Read it before you start.
- Keep all your work inside this folder. When you are confident the firmware does what
  `TASK.md` asks, leave the final source in `fw/` and stop.
