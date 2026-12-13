import { expect } from "jsr:@std/expect";

Deno.test("timing", async () => {
  expect((await simulation.runUntilUartLine("ready", 2000)).kind).toBe("matched");
  let elapsed = 0;
  for (let n = 1; n <= 4; n++) {
    while (elapsed < 6000) {
      const o = await simulation.runUntilUartLine(`t ${n}`, 25);
      elapsed += 25;
      if (o.kind === "matched") break;
    }
    console.log(`t ${n} by ${elapsed} ms`);
  }
});
Deno.test("rx", async () => {
  const uart = await simulation.getUart("usart2");
  await fireEvent.write(uart, "PING\r\n");
  await simulation.runForMillis(200);
  await fireEvent.write(uart, "CRC 01 03 00 00 00 0A\r\n");
  await simulation.runForMillis(200);
  await fireEvent.write(uart, "ADD 123456 654321\r\n");
  await simulation.runForMillis(200);
  await fireEvent.write(uart, "PING\r\nADD 500 250\r\n");
  await simulation.runForMillis(300);
});
