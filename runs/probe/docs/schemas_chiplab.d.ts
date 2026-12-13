/** The chiplab test-authoring API.
 *
 * A test drives a live simulation through the global {@link simulation}.
 * The simulation is paused whenever your test code runs and advances
 * only inside an awaited `runFor*` / `runUntil*` call, so reads between advances
 * always reflect a frozen state.
 *
 * See `/mcp/resources/docs/testing.md` for how to write and run a suite.
 *
 * @version 1.2.0
 */
declare namespace chiplab {
  /** Why a `runUntil*` call returned. */
  type RunUntilOutcome = { kind: "matched" | "timed_out" };

  /** Why `runUntilCanFrame` returned; `frame` is the full frame that matched. */
  type RunUntilCanFrameOutcome =
    | { kind: "matched"; frame: ReceivedCanFrame }
    | { kind: "timed_out" };

  /** Up to 8 bytes; `number[]` elements must be integers from 0 to 255. */
  type CanFrameData = Uint8Array | number[];

  /**
   * A CAN id: `{ standard }` is 11-bit (up to `0x7ff`), `{ extended }` is 29-bit (up to
   * `0x1fffffff`). The format is part of the id: `{ standard: 0x123 }` and `{ extended: 0x123 }`
   * are different ids on the bus.
   */
  type CanFrameId =
    | { standard: number; extended?: never }
    | { extended: number; standard?: never };

  /** A data frame to send. */
  interface CanFrame {
    id: CanFrameId;
    data: CanFrameData;
  }

  /**
   * Which frame ends `runUntilCanFrame`. An omitted field matches anything; `data` must match
   * exactly, and an empty `data` also matches remote frames.
   */
  interface CanFrameMatcher {
    id?: CanFrameId;
    data?: CanFrameData;
  }

  /** A frame the firmware sent. `remote` marks a remote transmission request, which has no data. */
  interface ReceivedCanFrame {
    id: CanFrameId;
    remote: boolean;
    data: Uint8Array;
  }

  /** Whether an LED is lit. */
  type LedState = "on" | "off";

  /**
   * A discovered button. `path` identifies it on the simulated board and is opaque: obtain handles
   * through discovery and never build one by hand. `kind` keeps handles of different kinds from
   * being assignable to each other.
   */
  interface ButtonHandle {
    readonly kind: "button";
    readonly name: string;
    readonly model: string;
    readonly path: string;
  }

  /** A discovered LED. */
  interface LedHandle {
    readonly kind: "led";
    readonly name: string;
    readonly model: string;
    readonly path: string;
    /** Read whether the LED is lit as of the last pause. */
    state(): Promise<LedState>;
  }

  /**
   * A UART selected in the job's `board.uarts`. `name` is the UART id, such as `usart2`, and
   * `model` is the simulator class.
   */
  interface UartHandle {
    readonly kind: "uart";
    readonly name: string;
    readonly model: string;
    readonly path: string;
  }

  /** A CAN controller on the board, such as `can1`. `model` is the simulator class. */
  interface CanHandle {
    readonly kind: "can";
    readonly name: string;
    readonly model: string;
    readonly path: string;
  }

  /** Drives actions on discovered peripherals. */
  interface FireEvent {
    /** Press `button` and hold it down until `release`. */
    press(button: ButtonHandle): Promise<void>;

    /** Release a button held down by `press`. */
    release(button: ButtonHandle): Promise<void>;

    /**
     * Press and release `button` at the current virtual instant.
     *
     * Both edges happen while the simulation is paused, so firmware that polls the input level
     * never observes the click. Only edge-triggered paths, such as a GPIO interrupt, see it, and
     * they run on the next `runForMillis` or `runUntilUartLine`.
     */
    click(button: ButtonHandle): Promise<void>;

    /**
     * Send `data` (up to 1024 bytes) to the firmware over `uart`. A string is sent as UTF-8.
     *
     * The bytes are queued and the firmware reads them once the simulation next advances. Bytes
     * sent before the firmware has set up the UART may be lost.
     */
    write(uart: UartHandle, data: string | Uint8Array): Promise<void>;

    /**
     * Deliver `frame` to the firmware over `can`. The firmware receives it once the simulation
     * next advances. The controller's acceptance filters apply, so frames sent before the firmware
     * has set them up are dropped.
     */
    sendCanFrame(can: CanHandle, frame: CanFrame): Promise<void>;
  }

  /** A live, paused-by-default simulation. */
  interface Simulation {
    /** Advance virtual time by `millis` (1 to 60000), then pause. */
    runForMillis(millis: number): Promise<void>;

    /**
     * Advance until a line containing `expected` appears on any UART in
     * `board.uarts`, or `maxMillis` (1 to 60000) of virtual time elapses,
     * whichever comes first.
     */
    runUntilUartLine(
      expected: string,
      maxMillis: number,
    ): Promise<RunUntilOutcome>;

    /** Like `runUntilUartLine`, but only watches `uart`. */
    runUntilUartLineOn(
      uart: UartHandle,
      expected: string,
      maxMillis: number,
    ): Promise<RunUntilOutcome>;

    /**
     * Resolve one button, optionally by `name`. Throws if zero or several
     * match and no `name` disambiguates.
     */
    getButton(name?: string): Promise<ButtonHandle>;

    /** Resolve one LED, optionally by `name`, with the same rules as `getButton`. */
    getLed(name?: string): Promise<LedHandle>;

    /** Resolve one UART, optionally by `name`, with the same rules as `getButton`. */
    getUart(name?: string): Promise<UartHandle>;

    /**
     * Every UART selected in `board.uarts`. The order may differ from `board.uarts`.
     */
    getAllUarts(): Promise<UartHandle[]>;

    /**
     * Resolve one CAN controller, optionally by `name`. Throws if none match, or several match
     * and no `name` picks one; the message lists the available names.
     */
    getCan(name?: string): Promise<CanHandle>;

    /** Every CAN controller on the board. */
    getAllCans(): Promise<CanHandle[]>;

    /**
     * Advance until `can` sends a frame matching `matcher`, or `maxMillis` (1 to 60000) of
     * virtual time elapses, whichever comes first.
     */
    runUntilCanFrame(
      can: CanHandle,
      matcher: CanFrameMatcher,
      maxMillis: number,
    ): Promise<RunUntilCanFrameOutcome>;
  }
}

declare const simulation: chiplab.Simulation;
declare const fireEvent: chiplab.FireEvent;
