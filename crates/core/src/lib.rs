//! Nexa-core — knowledge-base engine with embedding, search, and OCR.
//!
//! This crate provides the core functionality for ingesting, parsing,
//! embedding, and searching personal knowledge documents.  An optional
//! OCR module (feature-gated) adds ONNX-based PaddleOCR for extracting
//! text from images and scanned PDFs.

/// Application directory name used under the OS data dir.
/// Changed from "ask-myself" to "nexa" in the v0.x.x rebrand.
pub const APP_DIR: &str = "nexa";

/// User-agent string for outbound HTTP requests.
pub const USER_AGENT: &str = "nexa/1.0";

pub mod activity;
pub mod agent;
pub mod agent_pointer;
pub mod agent_run;
pub mod agent_session;
pub mod app_settings;
pub mod appearance;
pub mod approval;
mod background_process;
pub mod behavioral_eval;
pub mod browser_runtime;
mod capability_credentials;
pub mod capability_package;
pub mod capability_registry;
pub mod chat_worktrees;
pub mod citations;
pub mod code_review;
pub mod collection_review;
pub mod companion;
pub mod compile;
pub mod connection_sync;
pub mod context_history;
pub mod context_maintenance;
pub mod context_pack;
pub mod context_policy;
pub(crate) mod control_history;
pub mod conversation;
pub mod crypto;
pub mod dashscope_speech;
pub mod db;
pub mod db_executor;
mod document_structure;
pub mod dreaming;
pub mod dreaming_scope;
pub mod ecosystem;
pub mod embed;
pub mod embedding_job;
pub mod embedding_provider_catalog;
pub mod error;
#[cfg(any(feature = "developer-eval", test))]
pub mod eval_harness;
pub mod event_claim_graph;
pub mod evidence;
pub mod evidence_collections;
pub mod evidence_verifier;
pub mod evolution;
pub mod execution_environment;
pub mod external_agent;
pub mod feedback;
pub mod file_checkpoint;
pub mod file_mutation;
pub mod font_assets;
pub mod git_workspace;
mod google_audio;
pub mod graph_retrieval;
pub mod image_provider_catalog;
pub mod index;
pub mod ingest;
pub mod intelligence;
pub mod interaction;
pub mod knowledge_graph;
pub mod knowledge_jobs;
pub mod knowledge_loop;
pub mod learning;
mod lexical;
pub mod lint;
pub mod live_analysis;
pub mod llm;
pub mod local_storage;
pub mod managed_assets;
pub mod managed_process;
pub mod mcp;
pub mod media;
pub mod media_generation;
pub mod migrations;
pub mod mixture_of_agents;
pub mod model_catalog;
pub mod model_choices;
pub mod models;
pub mod nexa_mode;
pub mod observed_interaction;
#[cfg(feature = "ocr")]
pub mod ocr;
#[cfg(not(feature = "ocr"))]
#[path = "ocr_disabled.rs"]
pub mod ocr;
pub mod office_live_bridge;
pub mod office_runtime;
pub mod openrouter_images;
pub mod package_host;
pub mod parse;
#[cfg(feature = "document-processing")]
mod pdf_images;
#[cfg(feature = "pdf-render")]
mod pdf_render;
pub mod persona;
pub mod personalization;
pub mod phone_chat_projects;
pub mod playbook;
pub mod plugins;
pub mod policy_engine;
pub mod portable_workspace;
pub mod preview;
pub mod privacy;
mod private_database;
pub mod project;
pub mod project_hooks;
pub mod project_memory;
pub mod project_runtime;
pub mod protocol_exports;
pub mod provider_catalog;
pub mod provider_credentials;
pub mod provider_registry;
#[cfg(any(feature = "developer-eval", test))]
pub mod quality_eval;
pub mod quality_profile;
pub mod rag;
pub mod realtime_transcription;
pub mod run_event_outbox;
pub mod runtime;
pub mod runtime_receipts;
pub mod search;
mod sensitive_data;
pub mod service_credentials;
pub mod settings_schema_v2;
pub mod shell_environment;
pub mod skills;
mod snapshot_store;
pub mod source_tree;
pub mod sources;
pub mod speech_credentials;
mod speech_http;
pub mod speech_to_text;
pub mod storage_optimization;
pub mod storage_usage;
pub mod stream_projection;
pub mod system_one;
pub mod task_orchestrator;
pub mod task_run;
pub mod task_run_presentation;
pub mod task_timeline;
pub mod text_window;
pub mod theme_resource_plugin;
pub mod tool_access;
pub mod tool_argument_projection;
pub mod tool_visibility_policy;
pub mod tools;
pub mod trace;
pub mod trajectory;
pub mod tts_provider_catalog;
pub mod turn_file_changes;
pub mod usage_analytics;
pub mod usage_snapshot;
pub mod user_extensions;
pub mod vector_store;
#[cfg(feature = "video")]
pub mod video;
pub mod video_provider_catalog;
pub mod vision_router;
pub mod visual_document;
pub mod voice_audio_spool;
pub mod watcher;
pub mod web_search;
pub mod wiki;
pub mod work_plan;
pub mod workflow_authoring;
pub mod workflow_automation;
pub mod workflow_catalog;
pub mod workflow_execution;
pub mod workflow_graph;
pub mod workflow_ir;
pub mod workflow_scheduler;
pub mod workflow_verification;
pub mod workspace;
pub mod workspace_rules;

#[cfg(test)]
mod architecture_fitness;

pub mod knowledge_services;

pub mod extraction_batches;
pub mod field_orders;
pub mod research_workspace;
