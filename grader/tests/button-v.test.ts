import { expect } from "jsr:@std/expect";

const state = async () => await (await simulation.getLed("LD6")).state();
const click = async () => await fireEvent.click(await simulation.getButton("B1"));

Deno.test("1 prints ready", async () => {
  expect((await simulation.runUntilUartLine("ready", 2000)).kind).toBe("matched");
});
Deno.test("2 LED starts off", async () => {
  await simulation.runForMillis(50);
  expect(await state()).toBe("off");
});
Deno.test("3 a click turns it on", async () => {
  await click();
  expect((await simulation.runUntilUartLine("BLUE on", 300)).kind).toBe("matched");
  expect(await state()).toBe("on");
});
Deno.test("4 the next click turns it off", async () => {
  await simulation.runForMillis(100);
  await click();
  expect((await simulation.runUntilUartLine("BLUE off", 300)).kind).toBe("matched");
  expect(await state()).toBe("off");
});
Deno.test("5 three clicks count three times", async () => {
  for (let i = 0; i < 3; i++) {
    await simulation.runForMillis(100);
    await click();
  }
  await simulation.runForMillis(300);
  expect(await state()).toBe("on");
});
Deno.test("6 nothing changes without a click", async () => {
  const before = await state();
  expect((await simulation.runUntilUartLine("BLUE", 1000)).kind).toBe("timed_out");
  expect(await state()).toBe(before);
});
