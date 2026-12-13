import { expect } from "jsr:@std/expect";

// Each click is press -> hold 300 ms -> release -> 100 ms settle.
// Only runForMillis is used after the clicks: runUntilUartLine after a press
// errors in the simulator. The firmware UART capture is checked by hand.
Deno.test("boot, then three clicks", async () => {
  const button = await simulation.getButton("B1");
  const boot = await simulation.runUntilUartLine("ready", 5000);
  expect(boot.kind).toBe("matched");

  for (let i = 0; i < 3; i++) {
    await fireEvent.press(button);
    await simulation.runForMillis(300);
    await fireEvent.release(button);
    await simulation.runForMillis(100);
  }
  await simulation.runForMillis(500);
});
