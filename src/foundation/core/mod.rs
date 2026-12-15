//! Test-run bookkeeping: result records and the reports made from them.

#[cfg(feature = "allure")]
pub mod allure;
#[cfg(feature = "allure")]
pub(crate) mod allure_sink;
pub mod dashboard;
#[cfg(feature = "testing")]
pub(crate) mod deadline;
pub mod junit;
pub mod log_helper;

pub(crate) mod evidence;
pub mod report_helper;
pub mod test_run;
