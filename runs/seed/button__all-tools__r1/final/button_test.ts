import { expect } from "jsr:@std/expect";

Deno.test("firmware prints ready and LD4 starts off", async () => {
  const uart = await simulation.getUart("usart2");
  const led = await simulation.getLed("LD4");

  const boot = await simulation.runUntilUartLineOn(uart, "ready", 2000);
  expect(boot.kind).toBe("matched");
  expect(await led.state()).toBe("off");
});

Deno.test("each click toggles LD4 and prints the new state", async () => {
  const uart = await simulation.getUart("usart2");
  const button = await simulation.getButton("B1");
  const led = await simulation.getLed("LD4");

  await simulation.runUntilUartLineOn(uart, "ready", 2000);

  await fireEvent.click(button);
  const on = await simulation.runUntilUartLineOn(uart, "LED on", 1000);
  expect(on.kind).toBe("matched");
  await simulation.runForMillis(50);
  expect(await led.state()).toBe("on");

  await fireEvent.click(button);
  const off = await simulation.runUntilUartLineOn(uart, "LED off", 1000);
  expect(off.kind).toBe("matched");
  await simulation.runForMillis(50);
  expect(await led.state()).toBe("off");
});

Deno.test("a held press counts as exactly one click", async () => {
  const uart = await simulation.getUart("usart2");
  const button = await simulation.getButton("B1");
  const led = await simulation.getLed("LD4");

  await simulation.runUntilUartLineOn(uart, "ready", 2000);

  // Previous test left LD4 off, so a single held click must turn it on.
  expect(await led.state()).toBe("off");

  await fireEvent.press(button);
  const on = await simulation.runUntilUartLineOn(uart, "LED on", 1000);
  expect(on.kind).toBe("matched");
  await simulation.runForMillis(300);
  await fireEvent.release(button);
  await simulation.runForMillis(300);
  expect(await led.state()).toBe("on");
});

Deno.test("LD4 is unchanged without clicks", async () => {
  const led = await simulation.getLed("LD4");

  // Carries over from the previous test: one held click left LD4 on.
  expect(await led.state()).toBe("on");
  await simulation.runForMillis(1000);
  expect(await led.state()).toBe("on");
});
