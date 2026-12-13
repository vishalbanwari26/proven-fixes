import { expect } from "jsr:@std/expect";

Deno.test("diag press/hold", async () => {
  const button = await simulation.getButton("B1");
  const boot = await simulation.runUntilUartLine("ready", 5000);
  console.log("boot", JSON.stringify(boot));

  await fireEvent.press(button);
  console.log("pressed");
  await simulation.runForMillis(300);
  console.log("ran 300ms while held");
  await fireEvent.release(button);
  console.log("released");
  await simulation.runForMillis(100);
  console.log("ran 100ms after release");
  const r = await simulation.runForMillis(200);
  console.log("ran 200ms more", JSON.stringify(r));
});
