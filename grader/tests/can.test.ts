import { expect } from "jsr:@std/expect";

const can = async () => await simulation.getCan("can1");
const reply = async (data: number[], ms = 300) =>
  await simulation.runUntilCanFrame(await can(), { id: { standard: 0x101 }, data }, ms);

Deno.test("1 prints ready", async () => {
  expect((await simulation.runUntilUartLine("ready", 2000)).kind).toBe("matched");
});
Deno.test("2 answers with the bytes reversed", async () => {
  await fireEvent.sendCanFrame(await can(), { id: { standard: 0x100 }, data: [1, 2, 3] });
  expect((await reply([3, 2, 1])).kind).toBe("matched");
});
Deno.test("3 eight bytes", async () => {
  await fireEvent.sendCanFrame(await can(), { id: { standard: 0x100 }, data: [1, 2, 3, 4, 5, 6, 7, 8] });
  expect((await reply([8, 7, 6, 5, 4, 3, 2, 1])).kind).toBe("matched");
});
Deno.test("4 other ids get no answer", async () => {
  await fireEvent.sendCanFrame(await can(), { id: { standard: 0x200 }, data: [9] });
  expect((await simulation.runUntilCanFrame(await can(), {}, 300)).kind).toBe("timed_out");
});
Deno.test("5 an extended id gets no answer", async () => {
  await fireEvent.sendCanFrame(await can(), { id: { extended: 0x100 }, data: [7] });
  expect((await simulation.runUntilCanFrame(await can(), {}, 300)).kind).toBe("timed_out");
});
Deno.test("6 back to back frames are all answered in order", async () => {
  await fireEvent.sendCanFrame(await can(), { id: { standard: 0x100 }, data: [0x11] });
  await fireEvent.sendCanFrame(await can(), { id: { standard: 0x100 }, data: [0x21, 0x22] });
  await fireEvent.sendCanFrame(await can(), { id: { standard: 0x100 }, data: [0x31, 0x32, 0x33] });
  expect((await reply([0x11])).kind).toBe("matched");
  expect((await reply([0x22, 0x21])).kind).toBe("matched");
  expect((await reply([0x33, 0x32, 0x31])).kind).toBe("matched");
});
