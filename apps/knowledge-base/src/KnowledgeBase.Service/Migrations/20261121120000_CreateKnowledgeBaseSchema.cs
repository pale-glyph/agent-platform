using KnowledgeBase.Service.Persistence;
using Microsoft.EntityFrameworkCore.Infrastructure;
using Microsoft.EntityFrameworkCore.Migrations;

#nullable disable
namespace KnowledgeBase.Service.Migrations;

[DbContext(typeof(KnowledgeBaseDbContext))]
[Migration("20261121120000_CreateKnowledgeBaseSchema")]
public partial class CreateKnowledgeBaseSchema : Migration
{
    protected override void Up(MigrationBuilder migrationBuilder)
    {
        migrationBuilder.Sql("CREATE EXTENSION IF NOT EXISTS vector;");
        migrationBuilder.CreateTable(
            name: "knowledge_bases",
            columns: t => new
            {
                id = t.Column<Guid>(nullable: false),
                project_id = t.Column<Guid>(nullable: false),
                name = t.Column<string>(maxLength: 200, nullable: false),
                description = t.Column<string>(maxLength: 4000, nullable: true),
                embedding_model = t.Column<string>(nullable: false),
                chunk_size_tokens = t.Column<int>(nullable: false),
                chunk_overlap_tokens = t.Column<int>(nullable: false),
                status = t.Column<string>(nullable: false),
                created_at = t.Column<DateTimeOffset>(nullable: false),
                updated_at = t.Column<DateTimeOffset>(nullable: false),
                deleted_at = t.Column<DateTimeOffset>(nullable: true),
                row_version = t.Column<uint>(nullable: false),
            },
            constraints: t => t.PrimaryKey("PK_knowledge_bases", x => x.id)
        );
        migrationBuilder.CreateTable(
            name: "knowledge_base_documents",
            columns: t => new
            {
                id = t.Column<Guid>(nullable: false),
                project_id = t.Column<Guid>(nullable: false),
                knowledge_base_id = t.Column<Guid>(nullable: false),
                external_id = t.Column<string>(maxLength: 512, nullable: true),
                title = t.Column<string>(maxLength: 512, nullable: false),
                metadata = t.Column<string>(type: "jsonb", nullable: false),
                active_revision_id = t.Column<Guid>(nullable: true),
                indexing_status = t.Column<string>(nullable: false),
                last_indexed_at = t.Column<DateTimeOffset>(nullable: true),
                last_error_code = t.Column<string>(maxLength: 100, nullable: true),
                last_error_message = t.Column<string>(maxLength: 2000, nullable: true),
                created_at = t.Column<DateTimeOffset>(nullable: false),
                updated_at = t.Column<DateTimeOffset>(nullable: false),
                deleted_at = t.Column<DateTimeOffset>(nullable: true),
                row_version = t.Column<uint>(nullable: false),
            },
            constraints: t =>
            {
                t.PrimaryKey("PK_knowledge_base_documents", x => x.id);
                t.ForeignKey(
                    "FK_knowledge_base_documents_knowledge_bases_knowledge_base_id",
                    x => x.knowledge_base_id,
                    "knowledge_bases",
                    "id",
                    onDelete: ReferentialAction.Restrict
                );
            }
        );
        migrationBuilder.CreateTable(
            name: "knowledge_base_document_revisions",
            columns: t => new
            {
                id = t.Column<Guid>(nullable: false),
                project_id = t.Column<Guid>(nullable: false),
                knowledge_base_id = t.Column<Guid>(nullable: false),
                document_id = t.Column<Guid>(nullable: false),
                revision_number = t.Column<int>(nullable: false),
                content = t.Column<string>(type: "text", nullable: false),
                content_sha256 = t.Column<string>(nullable: false),
                embedding_model = t.Column<string>(nullable: false),
                chunk_size_tokens = t.Column<int>(nullable: false),
                chunk_overlap_tokens = t.Column<int>(nullable: false),
                status = t.Column<string>(nullable: false),
                attempt_count = t.Column<int>(nullable: false),
                created_at = t.Column<DateTimeOffset>(nullable: false),
                indexed_at = t.Column<DateTimeOffset>(nullable: true),
            },
            constraints: t =>
            {
                t.PrimaryKey("PK_knowledge_base_document_revisions", x => x.id);
                t.ForeignKey(
                    "FK_knowledge_base_document_revisions_documents_document_id",
                    x => x.document_id,
                    "knowledge_base_documents",
                    "id",
                    onDelete: ReferentialAction.Restrict
                );
            }
        );
        migrationBuilder.CreateTable(
            name: "knowledge_base_indexing_jobs",
            columns: t => new
            {
                id = t.Column<Guid>(nullable: false),
                project_id = t.Column<Guid>(nullable: false),
                knowledge_base_id = t.Column<Guid>(nullable: false),
                document_id = t.Column<Guid>(nullable: false),
                revision_id = t.Column<Guid>(nullable: false),
                status = t.Column<string>(nullable: false),
                attempt_count = t.Column<int>(nullable: false),
                created_at = t.Column<DateTimeOffset>(nullable: false),
                lease_until = t.Column<DateTimeOffset>(nullable: true),
                failure_code = t.Column<string>(nullable: true),
                failure_message = t.Column<string>(nullable: true),
            },
            constraints: t => t.PrimaryKey("PK_knowledge_base_indexing_jobs", x => x.id)
        );
        migrationBuilder.CreateTable(
            name: "knowledge_base_outbox_messages",
            columns: t => new
            {
                id = t.Column<Guid>(nullable: false),
                job_id = t.Column<Guid>(nullable: false),
                project_id = t.Column<Guid>(nullable: false),
                event_type = t.Column<string>(nullable: false),
                payload = t.Column<string>(type: "jsonb", nullable: false),
                created_at = t.Column<DateTimeOffset>(nullable: false),
                published_at = t.Column<DateTimeOffset>(nullable: true),
            },
            constraints: t => t.PrimaryKey("PK_knowledge_base_outbox_messages", x => x.id)
        );
        migrationBuilder.CreateTable(
            name: "knowledge_base_document_chunks",
            columns: t => new
            {
                id = t.Column<Guid>(nullable: false),
                project_id = t.Column<Guid>(nullable: false),
                knowledge_base_id = t.Column<Guid>(nullable: false),
                document_id = t.Column<Guid>(nullable: false),
                document_revision_id = t.Column<Guid>(nullable: false),
                chunk_index = t.Column<int>(nullable: false),
                token_start = t.Column<int>(nullable: false),
                token_end = t.Column<int>(nullable: false),
                text = t.Column<string>(type: "text", nullable: false),
                content_sha256 = t.Column<string>(nullable: false),
                embedding = t.Column<string>(type: "vector(384)", nullable: false),
            },
            constraints: t =>
            {
                t.PrimaryKey("PK_knowledge_base_document_chunks", x => x.id);
                t.ForeignKey(
                    "FK_knowledge_base_document_chunks_revisions_document_revision_id",
                    x => x.document_revision_id,
                    "knowledge_base_document_revisions",
                    "id",
                    onDelete: ReferentialAction.Restrict
                );
            }
        );
        migrationBuilder.CreateIndex(
            "IX_knowledge_bases_project_id_name",
            "knowledge_bases",
            new[] { "project_id", "name" },
            unique: true,
            filter: "deleted_at IS NULL"
        );
        migrationBuilder.CreateIndex(
            "IX_knowledge_base_documents_project_id_knowledge_base_id",
            "knowledge_base_documents",
            new[] { "project_id", "knowledge_base_id" }
        );
        migrationBuilder.CreateIndex(
            "IX_knowledge_base_documents_knowledge_base_id_external_id",
            "knowledge_base_documents",
            new[] { "knowledge_base_id", "external_id" },
            unique: true,
            filter: "external_id IS NOT NULL AND deleted_at IS NULL"
        );
        migrationBuilder.CreateIndex(
            "IX_knowledge_base_document_revisions_document_id_revision_number",
            "knowledge_base_document_revisions",
            new[] { "document_id", "revision_number" },
            unique: true
        );
        migrationBuilder.CreateIndex(
            "IX_knowledge_base_document_chunks_revision_index",
            "knowledge_base_document_chunks",
            new[] { "document_revision_id", "chunk_index" },
            unique: true
        );
        migrationBuilder.CreateIndex(
            "IX_knowledge_base_document_chunks_project_kb",
            "knowledge_base_document_chunks",
            new[] { "project_id", "knowledge_base_id" }
        );
        migrationBuilder.Sql(
            "CREATE INDEX ix_knowledge_base_document_chunks_embedding ON knowledge_base_document_chunks USING hnsw (embedding vector_cosine_ops);"
        );
        migrationBuilder.CreateIndex(
            "IX_knowledge_base_indexing_jobs_status_created_at",
            "knowledge_base_indexing_jobs",
            new[] { "status", "created_at" }
        );
        migrationBuilder.CreateIndex(
            "IX_knowledge_base_indexing_jobs_revision_id",
            "knowledge_base_indexing_jobs",
            "revision_id",
            unique: true
        );
        migrationBuilder.CreateIndex(
            "IX_knowledge_base_outbox_messages_job_id",
            "knowledge_base_outbox_messages",
            "job_id",
            unique: true
        );
    }

    protected override void Down(MigrationBuilder migrationBuilder)
    {
        migrationBuilder.DropTable("knowledge_base_document_chunks");
        migrationBuilder.DropTable("knowledge_base_outbox_messages");
        migrationBuilder.DropTable("knowledge_base_indexing_jobs");
        migrationBuilder.DropTable("knowledge_base_document_revisions");
        migrationBuilder.DropTable("knowledge_base_documents");
        migrationBuilder.DropTable("knowledge_bases");
    }
}
