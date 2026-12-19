import { render } from "preact";
import { App } from "./App";
import { installErrorForwarding } from "./hostLog";
import "./style.css";

installErrorForwarding();
render(<App />, document.getElementById("app")!);
