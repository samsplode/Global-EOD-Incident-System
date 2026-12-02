const SAMPLE_CSV: Record<string, string> = {
  cmdb_ci: `name,ci_class,operational_status
Demo Customer Portal,application,operational
Demo PostgreSQL Cluster,database,installed
Demo Web Node,server,operational`,
  task: `number,short_description,description,state,priority
TASK-DEMO-{run}-01,Review nightly backup status,Confirm that the latest backup completed successfully.,new,2
TASK-DEMO-{run}-02,Rotate application credentials,Coordinate credential rotation with the service owner.,in_progress,3
TASK-DEMO-{run}-03,Review monitoring thresholds,Check alert thresholds after the latest capacity increase.,on_hold,4`,
  problem: `number,short_description,description,state,priority,root_cause
PRB-DEMO-{run}-01,Intermittent portal latency,Investigate repeated response-time spikes.,new,2,Database connection pool saturation
PRB-DEMO-{run}-02,Delayed inventory synchronization,Find the cause of the recurring synchronization delay.,in_progress,3,Worker queue backlog`,
  change_request: `number,short_description,description,state,priority,risk
CHG-DEMO-{run}-01,Upgrade customer portal runtime,Deploy the supported runtime update to the portal.,new,2,moderate
CHG-DEMO-{run}-02,Expand database storage,Increase storage capacity during the approved window.,new,3,low`,
  knowledge: `title,text
Demo: Restarting the customer portal,Use the service console to restart the portal after confirming no deployment is active.
Demo: Checking a failed backup,Verify the backup agent status and review the latest job output before retrying.`,
  alert: `source,severity
demo-monitoring,2
demo-capacity-check,3`,
};

export function getSampleCsv(tableName: string): string | undefined {
  const csv = SAMPLE_CSV[tableName];
  if (!csv) return undefined;
  const run = Date.now().toString(36).toUpperCase();
  return `${csv.replace(/\{run\}/g, run)}\n`;
}
