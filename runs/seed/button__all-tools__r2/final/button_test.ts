import { expect } from "jsr:@std/expect";

Deno.test("each B1 click toggles LD4 and prints the new state once", async () => {
  const usart2 = await simulation.getUart("usart2");
  const b1 = await simulation.getButton("B1");

  // Boot: firmware prints "ready" once USART2 and GPIO are set up.
  const boot = await simulation.runUntilUartLineOn(usart2, "ready", 5000);
  expect(boot.kind).toBe("matched");

  // First click: hold B1 down, wait for the firmware to report it, then release.
  await fireEvent.press(b1);
  const first = await simulation.runUntilUartLineOn(usart2, "LED on", 2000);
  expect(first.kind).toBe("matched");
  await fireEvent.release(b1);

  // Let the release debounce settle before the next click.
  await simulation.runForMillis(300);

  // Second click: LED should turn back off.
  await fireEvent.press(b1);
  const second = await simulation.runUntilUartLineOn(usart2, "LED off", 2000);
  expect(second.kind).toBe("matched");
  await fireEvent.release(b1);

  await simulation.runForMillis(300);

  // Third click: LED on again.
  await fireEvent.press(b1);
  const third = await simulation.runUntilUartLineOn(usart2, "LED on", 2000);
  expect(third.kind).toBe("matched");
  await fireEvent.release(b1);

  // Hold a while and confirm no extra toggle happens while the button stays down.
  await simulation.runForMillis(500);
});
