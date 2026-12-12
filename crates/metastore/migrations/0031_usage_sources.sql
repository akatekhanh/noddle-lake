-- Metastore schema, version 31 (phase 11 metering, business-spec
-- platform_operations.metering): the usage rollup's sources for the meters
-- that had none.
--
-- managed_storage is a daily snapshot of each saas catalog's managed table
-- bytes (the current Iceberg snapshot's total-files-size), vector_search is
-- endpoint hours, serving is mart refresh runs (serve_copy jobs, already
-- readable). The rollup reads its tenant sources as lake_scheduler, so it
-- gets SELECT - and a read-only policy - on the catalog tables it sums and on
-- vector_search_endpoints. Nothing is writable by it here; the ledger is
-- still written as lake_platform only.

GRANT SELECT ON catalogs, schemas, tables, vector_search_endpoints TO lake_scheduler;

CREATE POLICY scheduler_read ON catalogs FOR SELECT TO lake_scheduler USING (true);
CREATE POLICY scheduler_read ON schemas FOR SELECT TO lake_scheduler USING (true);
CREATE POLICY scheduler_read ON tables FOR SELECT TO lake_scheduler USING (true);
CREATE POLICY scheduler_read ON vector_search_endpoints FOR SELECT TO lake_scheduler USING (true);
