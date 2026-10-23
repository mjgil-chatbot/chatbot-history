//! GC, retention, import/export, and integrity tests
//!
//! Task 75: Complete CLI `gc` - GC library APIs and planning
//! Task 76: Complete CLI `doctor` - integrity library APIs
//! Task 77: Complete CLI `export` - archive export APIs
//! Task 78: Complete CLI `import` - archive import APIs
//! Task 82: Complete import/export library APIs
//! Task 83: Complete garbage collection library APIs

#[cfg(test)]
mod test_gc_planning;

#[cfg(test)]
mod test_gc_execute;

#[cfg(test)]
mod test_gc_dry_run_planning;

#[cfg(test)]
mod test_protected_references;

#[cfg(test)]
mod test_reclaiming_unreachable_data;

#[cfg(test)]
mod test_gc_store_integration;

#[cfg(test)]
mod test_import_export_acceptance;

#[cfg(test)]
mod test_startup_recovery_acceptance;

#[cfg(test)]
mod test_doctor_integrity_acceptance;
