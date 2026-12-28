import { countClicks } from "./clicks";
import { runClocks } from "./clock";
import { runFiles } from "./files";
import { walk } from "./flock";
import { runIcons } from "./icons";
import { runLoad } from "./load";
import { runSounds } from "./sounds";
import { countVisit } from "./visits";

countVisit();
countClicks();
walk();
runClocks();
runLoad();
runFiles();
runIcons();
runSounds();
