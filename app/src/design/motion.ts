// Анимации целиком: сцена, рассвет, переходы в CSS. Выключаются в настройках или в самой системе.

const system = matchMedia("(prefers-reduced-motion: reduce)");
let enabled = true;
const listeners = new Set<() => void>();

/** Ничего не должно двигаться: всё сразу принимает конечный вид. */
export const isStill = () => !enabled || system.matches;

function update() {
  document.documentElement.classList.toggle("still", isStill()); // переходы гасит base.css
  listeners.forEach((listener) => listener());
}
system.addEventListener("change", update);
update();

export function setAnimations(on: boolean) {
  if (enabled === on) return;
  enabled = on;
  update();
}

export function onMotionChange(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}
