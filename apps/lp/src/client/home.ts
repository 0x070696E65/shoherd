import { runApp } from "./app";
import { runClocks } from "./clock";
import { runFiles } from "./files";
import { walk } from "./flock";
import { runIcons } from "./icons";
import { runLoad } from "./load";
import { runLooks } from "./looks";
import { runSounds } from "./sounds";
import { countVisit } from "./visits";

countVisit();
walk();
runClocks();
runApp();
runLooks();
runLoad();
runFiles();
runIcons();
runSounds();
