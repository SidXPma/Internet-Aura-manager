const scenes = {
  light: ["Internet Aura Manager desktop queue in light mode", "Pause and resume transfers, and see the speed and time remaining for each file."],
  extension: ["Internet Aura Manager browser extension with a download link", "Review links in your browser before sending them to the Windows app."],
  dark: ["Internet Aura Manager desktop queue in dark mode", "Switch to a dark appearance while keeping the same download controls."],
};
const buttons = [...document.querySelectorAll("[data-screen]")];
const image = document.querySelector("#screen");
const caption = document.querySelector("#caption");
const play = document.querySelector("#play");
const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");
let index = 0;
let timer;

function show(next) {
  index = next;
  const key = buttons[index].dataset.screen;
  const [alt, description] = scenes[key];
  buttons.forEach((button, i) => button.setAttribute("aria-pressed", String(i === index)));
  image.src = "assets/" + key + ".png";
  image.alt = alt;
  caption.textContent = description;
  if (!reducedMotion.matches) image.animate([{ opacity: .45 }, { opacity: 1 }], { duration: 350 });
}

function stop() {
  clearInterval(timer);
  timer = undefined;
  play.textContent = "Play demo";
  play.setAttribute("aria-pressed", "false");
}
buttons.forEach((button, i) => button.addEventListener("click", () => {
  stop();
  show(i);
}));
play.addEventListener("click", () => {
  if (timer) {
    stop();
    return;
  }
  play.textContent = "Pause demo";
  play.setAttribute("aria-pressed", "true");
  show((index + 1) % buttons.length);
  timer = setInterval(() => show((index + 1) % buttons.length), 3400);
});
