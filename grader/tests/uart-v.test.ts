import { expect } from "jsr:@std/expect";

const uart = async () => await simulation.getUart("usart2");

Deno.test("1 prints ready", async () => {
  expect((await simulation.runUntilUartLine("ready", 2000)).kind).toBe("matched");
});
Deno.test("2 HELLO", async () => {
  await fireEvent.write(await uart(), "HELLO\r\n");
  expect((await simulation.runUntilUartLine("HI", 500)).kind).toBe("matched");
});
Deno.test("3 MUL", async () => {
  await fireEvent.write(await uart(), "MUL 999 1000\r\n");
  expect((await simulation.runUntilUartLine("999000", 500)).kind).toBe("matched");
});
Deno.test("4 SUM", async () => {
  await fireEvent.write(await uart(), "SUM 01 02 03 FF\r\n");
  expect((await simulation.runUntilUartLine("05", 500)).kind).toBe("matched");
});
Deno.test("5 unknown is ERR", async () => {
  await fireEvent.write(await uart(), "FOO\r\n");
  expect((await simulation.runUntilUartLine("ERR", 500)).kind).toBe("matched");
});
Deno.test("6 commands in one burst", async () => {
  await fireEvent.write(await uart(), "HELLO\r\nMUL 12 12\r\nSUM 10 20 30\r\n");
  expect((await simulation.runUntilUartLine("HI", 500)).kind).toBe("matched");
  expect((await simulation.runUntilUartLine("144", 500)).kind).toBe("matched");
  expect((await simulation.runUntilUartLine("60", 500)).kind).toBe("matched");
});
