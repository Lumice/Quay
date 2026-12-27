import { mount, tick } from "svelte";
import { invoke } from "@tauri-apps/api/core";
import "@fontsource-variable/inter/index.css";
import "./app.css";
import App from "./App.svelte";

async function start() {
  const target = document.getElementById("app");
  try {
    const info = await invoke("init");
    mount(App, { target, props: { info } });
    await tick();
  } catch (error) {
    target.textContent = `Quay could not start. ${error}`;
  }
  // Hidden webviews may suspend animation frames. Show after the DOM flush.
  await invoke("present", {
    background: document.documentElement.style.getPropertyValue("--bg"),
  });
}
start().catch(console.error);
