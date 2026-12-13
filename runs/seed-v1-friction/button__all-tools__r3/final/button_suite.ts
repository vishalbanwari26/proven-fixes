import { expect } from "jsr:@std/expect";

Deno.test("boots and prints ready", async () => {
  const uart = await simulation.getUart("usart2");
  const outcome = await simulation.runUntilUartLineOn(uart, "ready", 5000);
  expect(outcome.kind).toBe("matched");
});

Deno.test("each button click toggles LED exactly once", async () => {
  const uart = await simulation.getUart("usart2");
  const button = await simulation.getButton("B1");

  const boot = await simulation.runUntilUartLineOn(uart, "ready", 5000);
  expect(boot.kind).toBe("matched");

  const expected = ["LED on", "LED off", "LED on", "LED off"];
  for (const line of expected) {
    await fireEvent.press(button);
    await simulation.runForMillis(1000);
    await fireEvent.release(button);
    await simulation.runForMillis(1000);
    const outcome = await simulation.runUntilUartLineOn(uart, line, 5000);
    expect(outcome.kind).toBe("matched");
  }
});
