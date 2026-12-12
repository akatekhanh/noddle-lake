// Public surface of the Query insights area for other areas: the compute
// detail page can mount ComputeHealthPanel (it fetches getComputeHealth
// itself and explains CAN_MONITOR when refused).
export { ComputeHealthPanel, HealthView } from "./health/compute-health-panel";
export { Sparkline, type SparkPoint } from "./health/sparkline";
export { StateTimeline } from "./health/state-timeline";
