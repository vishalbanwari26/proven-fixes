import { expect } from "jsr:@std/expect";

const uart = async () => await simulation.getUart("usart2");

Deno.test("1 prints ready", async () => {
  expect((await simulation.runUntilUartLine("ready", 2000)).kind).toBe("matched");
});
Deno.test("2 PING", async () => {
  await fireEvent.write(await uart(), "PING\r\n");
  expect((await simulation.runUntilUartLine("PONG", 500)).kind).toBe("matched");
});
Deno.test("3 ADD", async () => {
  await fireEvent.write(await uart(), "ADD 123456 654321\r\n");
  expect((await simulation.runUntilUartLine("777777", 500)).kind).toBe("matched");
});
Deno.test("4 CRC", async () => {
  await fireEvent.write(await uart(), "CRC 01 03 00 00 00 0A\r\n");
  expect((await simulation.runUntilUartLine("CDC5", 500)).kind).toBe("matched");
});
Deno.test("5 unknown is ERR", async () => {
  await fireEvent.write(await uart(), "FOO\r\n");
  expect((await simulation.runUntilUartLine("ERR", 500)).kind).toBe("matched");
});
Deno.test("6 commands in one burst", async () => {
  await fireEvent.write(await uart(), "PING\r\nADD 500 250\r\nCRC 31 32 33 34 35 36 37 38 39\r\n");
  expect((await simulation.runUntilUartLine("PONG", 500)).kind).toBe("matched");
  expect((await simulation.runUntilUartLine("750", 500)).kind).toBe("matched");
  expect((await simulation.runUntilUartLine("4B37", 500)).kind).toBe("matched");
});
