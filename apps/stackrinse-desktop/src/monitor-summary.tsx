import { Activity, ArrowRight } from "lucide-react";
import type { AutomationState } from "./automation";

export const idleAutomation: AutomationState = {
  profiles: [], events: [], running: null, alerts: [], nextCheckAtMs: 0, monitorNotice: null,
  alertPrefs: { freeSpace: null, projectGrowth: null, storageGrowth: null, failures: false, recovery: false, cooldown: "half_hour" },
};

export function MonitorSummary({ state, open }: { state: AutomationState; open: () => void }) {
  const count = state.profiles.filter((profile) => profile.schedule?.enabled).length;
  const alerts = state.alerts.filter((alert) => alert.kind !== "recovery" && alert.active && !alert.dismissed).length;
  if (!state.profiles.length && !alerts) return null;
  return <section className="panel overviewInsightLink" aria-label="Automation status">
    <div><Activity size={19} /><span><strong>Automation</strong><small>{count} active {count === 1 ? "schedule" : "schedules"} · {alerts} current {alerts === 1 ? "alert" : "alerts"} · App open only</small></span></div>
    <button className="linkBtn" onClick={open}>Open Automation <ArrowRight size={14}/></button>
  </section>;
}

