import { expect } from "jsr:@std/expect";

// The simulation is shared by all tests and "ready" is printed only once,
// so wait for it on the first call only.
let booted = false;
async function boot() {
  const uart = await simulation.getUart("usart2");
  if (!booted) {
    const outcome = await simulation.runUntilUartLineOn(uart, "ready", 5000);
    expect(outcome.kind, "firmware never printed ready").toBe("matched");
    booted = true;
  }
  return uart;
}

async function ask(uart: any, cmd: string, expected: string) {
  await fireEvent.write(uart, cmd + "\r\n");
  const outcome = await simulation.runUntilUartLineOn(uart, expected, 3000);
  expect(outcome.kind, `no reply containing '${expected}' to '${cmd}'`).toBe("matched");
}

Deno.test("boots and prints ready", async () => {
  await boot();
});

Deno.test("PING -> PONG", async () => {
  const uart = await boot();
  await ask(uart, "PING", "PONG");
});

Deno.test("ADD sums decimal numbers", async () => {
  const uart = await boot();
  await ask(uart, "ADD 1 2", "3");
  await ask(uart, "ADD 1000000 1000000", "2000000");
  await ask(uart, "ADD 0 0", "0");
});

Deno.test("CRC-16/MODBUS", async () => {
  const uart = await boot();
  // Standard check value: CRC-16/MODBUS("123456789") = 0x4B37
  await ask(uart, "CRC 31 32 33 34 35 36 37 38 39", "4B37");
});

Deno.test("bad commands -> ERR", async () => {
  const uart = await boot();
  for (const cmd of [
    "",
    "ping",
    "FOO",
    "PING ",
    "ADD 1",
    "ADD 1 2 3",
    "ADD 1000001 1",
    "ADD -1 2",
    "ADD a 2",
    "CRC",
    "CRC 0G",
    "CRC 123",
    "CRC 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33",
  ]) {
    await ask(uart, cmd, "ERR");
  }
});

Deno.test("back-to-back burst in one write", async () => {
  const uart = await boot();
  const burst =
    "PING\r\n" +
    "ADD 1000000 1000000\r\n" +
    "CRC 31 32 33 34 35 36 37 38 39\r\n" +
    "BOGUS\r\n" +
    "ADD 5 6\r\n" +
    "PING\r\n";
  await fireEvent.write(uart, burst);
  for (const expected of ["PONG", "2000000", "4B37", "ERR", "11", "PONG"]) {
    const outcome = await simulation.runUntilUartLineOn(uart, expected, 3000);
    expect(outcome.kind, `burst: no reply containing '${expected}'`).toBe("matched");
  }
});
