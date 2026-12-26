//! Integration tests for deployment DB operations against a temporary SQLite database.

use lightpup::{db::Application, Database};

#[tokio::test]
async fn test_create_and_get_deployment() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::connect(&dir.path().join("test.db"))
        .await
        .unwrap();

    let project_id = "test-project-1";
    let app_id = "test-app-1";
    let deploy_id = "test-deploy-1";

    db.create_project(project_id, "Test Project", None)
        .await
        .unwrap();
    db.create_application(&Application {
        id: app_id.into(),
        project_id: project_id.into(),
        name: "test-app".into(),
        image: "nginx:latest".into(),
        port: 80,
        build_type: "static".into(),
        ..Default::default()
    })
    .await
    .unwrap();

    db.create_deployment(deploy_id, app_id, "v1").await.unwrap();

    let list = db.get_deployments(app_id).await.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, deploy_id);
    assert_eq!(list[0].status, "pending");

    db.update_deployment_status(deploy_id, "success", Some("Done"))
        .await
        .unwrap();

    let d = db.get_deployment(deploy_id).await.unwrap();
    assert_eq!(d.status, "success");
    assert_eq!(d.logs.as_deref(), Some("Done"));
    assert!(d.finished_at.is_some());
}
