import { expect } from "jsr:@std/expect";

const can = async () => await simulation.getCan("can1");
const reply = async (data: number[], ms = 300) =>
  await simulation.runUntilCanFrame(await can(), { id: { standard: 0x301 }, data }, ms);

Deno.test("1 prints ready", async () => {
  expect((await simulation.runUntilUartLine("ready", 2000)).kind).toBe("matched");
});
Deno.test("2 answers with count and sum", async () => {
  await fireEvent.sendCanFrame(await can(), { id: { standard: 0x300 }, data: [1, 2, 3] });
  expect((await reply([3, 6])).kind).toBe("matched");
});
Deno.test("3 eight bytes wrap modulo 256", async () => {
  await fireEvent.sendCanFrame(await can(), { id: { standard: 0x300 }, data: [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff] });
  expect((await reply([8, 0xf8])).kind).toBe("matched");
});
Deno.test("4 other ids get no answer", async () => {
  await fireEvent.sendCanFrame(await can(), { id: { standard: 0x400 }, data: [9] });
  expect((await simulation.runUntilCanFrame(await can(), {}, 300)).kind).toBe("timed_out");
});
Deno.test("5 an extended id gets no answer", async () => {
  await fireEvent.sendCanFrame(await can(), { id: { extended: 0x300 }, data: [7] });
  expect((await simulation.runUntilCanFrame(await can(), {}, 300)).kind).toBe("timed_out");
});
Deno.test("6 back to back frames are all answered in order", async () => {
  await fireEvent.sendCanFrame(await can(), { id: { standard: 0x300 }, data: [0x11] });
  await fireEvent.sendCanFrame(await can(), { id: { standard: 0x300 }, data: [0x21, 0x22] });
  await fireEvent.sendCanFrame(await can(), { id: { standard: 0x300 }, data: [0x80, 0x80, 0x01] });
  expect((await reply([1, 0x11])).kind).toBe("matched");
  expect((await reply([2, 0x43])).kind).toBe("matched");
  expect((await reply([3, 0x01])).kind).toBe("matched");
});
