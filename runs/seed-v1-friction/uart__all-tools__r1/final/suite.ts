import { expect } from "jsr:@std/expect";

async function exchange(uart: any, input: string, expected: string) {
  await fireEvent.write(uart, input);
  const outcome = await simulation.runUntilUartLineOn(uart, expected, 3000);
  expect(outcome.kind).toBe("matched");
}

Deno.test("command shell behaves as specified", async () => {
  const uart = await simulation.getUart("usart2");

  const boot = await simulation.runUntilUartLineOn(uart, "ready", 5000);
  expect(boot.kind).toBe("matched");

  await exchange(uart, "PING\r\n", "PONG");
  await exchange(uart, "ADD 1 2\r\n", "3");
  await exchange(uart, "ADD 0 0\r\n", "0");
  await exchange(uart, "ADD 1000000 1000000\r\n", "2000000");
  await exchange(uart, "CRC 31 32 33 34 35 36 37 38 39\r\n", "4B37");
  await exchange(uart, "CRC 01 03 00 00 00 01\r\n", "840A");
  await exchange(uart, "FOO\r\n", "ERR");
  await exchange(uart, "ADD 1000001 1\r\n", "ERR");
  await exchange(uart, "ADD 1\r\n", "ERR");
  await exchange(uart, "CRC\r\n", "ERR");
  await exchange(uart, "CRC 1G\r\n", "ERR");
  await exchange(uart, "PING\r\n", "PONG");
});

Deno.test("back-to-back commands in one burst", async () => {
  const uart = await simulation.getUart("usart2");
  await simulation.runUntilUartLineOn(uart, "ready", 5000);

  // Burst of four commands written at once; wait only for the final reply,
  // since earlier replies may already have been emitted during the same advance.
  await fireEvent.write(uart, "PING\r\nADD 4 5\r\nPING\r\nCRC 31 32 33 34 35 36 37 38 39\r\n");
  const d = await simulation.runUntilUartLineOn(uart, "4B37", 5000);
  expect(d.kind).toBe("matched");
});

Deno.test("second burst after a reply is still handled", async () => {
  const uart = await simulation.getUart("usart2");
  await simulation.runUntilUartLineOn(uart, "ready", 5000);

  await fireEvent.write(uart, "ADD 2 2\r\nADD 3 3\r\nPING\r\n");
  const e = await simulation.runUntilUartLineOn(uart, "PONG", 5000);
  expect(e.kind).toBe("matched");
});
