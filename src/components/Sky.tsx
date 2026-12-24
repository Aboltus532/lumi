import { useEffect, useRef } from "react";

const FLAKES = 70;

/** Night sky behind everything: slow aurora in CSS, falling snow on a canvas. */
export default function Sky() {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const canvas = ref.current!;
    const ctx = canvas.getContext("2d");
    if (!ctx || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    const flakes = Array.from({ length: FLAKES }, () => ({ x: Math.random(), y: Math.random(), r: 0.5 + Math.random() ** 3 * 2.4, drift: Math.random() * 6.3 }));
    const resize = () => {
      canvas.width = innerWidth;
      canvas.height = innerHeight;
    };
    resize();
    addEventListener("resize", resize);
    let last = 0;
    let frame = requestAnimationFrame(function draw(now) {
      frame = requestAnimationFrame(draw);
      if (now - last < 33) return;
      const dt = Math.min((now - last) / 1000, 0.1);
      last = now;
      ctx.clearRect(0, 0, canvas.width, canvas.height);
      ctx.fillStyle = "#eaf3fb";
      for (const f of flakes) {
        f.y += (dt * (8 + f.r * 13)) / canvas.height;
        if (f.y > 1.01) Object.assign(f, { y: -0.01, x: Math.random() });
        ctx.globalAlpha = 0.12 + f.r * 0.16;
        ctx.beginPath();
        ctx.arc(f.x * canvas.width + Math.sin(now / 2600 + f.drift) * 16, f.y * canvas.height, f.r, 0, 6.3);
        ctx.fill();
      }
    });
    return () => {
      cancelAnimationFrame(frame);
      removeEventListener("resize", resize);
    };
  }, []);
  return (
    <div className="sky" aria-hidden>
      <i />
      <i />
      <i />
      <canvas ref={ref} />
    </div>
  );
}
